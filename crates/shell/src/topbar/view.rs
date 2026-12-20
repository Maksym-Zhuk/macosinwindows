use std::collections::HashMap;

use std::time::Duration;

use config::AppTarget;
use config::{DateStyle, Indicator, TopBarConfig};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, ClickEvent, Context, Div, Entity,
    FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    ScrollDelta, ScrollEvent, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, Window, div,
};
use platform::appbar::{self, Edge, ShellEvent};
use platform::clock::{self, DateFormat, Now};
use platform::keyboard::{self, Layout};
use platform::status::Network;
use platform::window_style::SurfaceHandle;
use platform::{desktops, power, window_ops};

use super::menus::{self, DesktopAction, SystemAction};
use super::status::SystemStatus;
use super::tray::{self as bar_tray, TrayState, TrayView};
use super::volume::{self, VolumeView};
use crate::app_actions::{self, AppAction};
use crate::desktop::Desktop;
use crate::menu::{Closed, Row};
use crate::popup::{self, Placement};
use crate::programs::active_program;
use crate::shell::{self, Shell};
use crate::surfaces::Resources;
use crate::{menu, strings};
use crate::{notifications, quick_settings};

/// The clock is checked at least this often, so that it recovers quickly after
/// sleep or a change of the system time.
const CLOCK_CHECK: u64 = 5_000;
/// How often a bar that hides looks at the pointer.
const POINTER_POLL: Duration = Duration::from_millis(60);
/// How close to the top edge the pointer brings a hidden bar back.
const EDGE: f32 = 2.0;
/// How often the Bluetooth indicator looks at the radio and the devices.
const BLUETOOTH_POLL: Duration = Duration::from_secs(10);
/// Lets the hand leave the mouse, which would wake the screen at once.
const SLEEP_DELAY: Duration = Duration::from_millis(500);
/// Time for restored windows to come up.
const RESTORE_SETTLE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Popup {
    System,
    Program,
    Layout,
    Volume,
    Desktops,
    Tray,
}

pub struct TopBarView {
    /// The monitor this bar is on.
    screen: Bounds<Pixels>,
    desktop: Entity<Desktop>,
    system: Entity<SystemStatus>,
    surface: Option<SurfaceHandle>,
    /// The program of the active window; `None` on the desktop.
    program: Option<(String, AppTarget)>,
    /// Program names by key, filled in the background.
    names: HashMap<String, SharedString>,
    now: Now,
    /// Hidden while a full screen window is active.
    hidden: bool,
    /// Hides until the pointer touches the top edge.
    auto_hide: bool,
    /// The pointer is at the edge or on the bar.
    near: bool,
    popup: Option<(Popup, AnyWindowHandle)>,
    /// Counts popup requests, so that a late window is thrown away.
    generation: u64,
    /// Scrolling not yet turned into a volume step, in wheel notches.
    scrolled: f32,
    /// The icons of programs in the background.
    tray: Option<Entity<TrayState>>,
    /// Whether Bluetooth is on, and the device that is connected, if any.
    bluetooth: Option<(bool, Option<String>)>,
    _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<()>>,
}

/// Wheel notches in a scroll event; touchpads send many small parts. Upwards
/// is positive.
fn notches(delta: ScrollDelta) -> f32 {
    match delta {
        // Windows turns a notch into three lines by default.
        ScrollDelta::Lines(lines) => lines.y / 3.0,
        ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / 100.0,
    }
}

/// Collects scrolling and returns the volume change that is due, in percent.
fn scroll_change(pending: &mut f32, notches: f32) -> i32 {
    // Turning round starts afresh.
    if *pending * notches < 0.0 {
        *pending = 0.0;
    }
    *pending += notches;
    let whole = pending.trunc();
    *pending -= whole;
    whole as i32 * i32::from(volume::STEP)
}

/// A place in the bar, clickable or not.
fn cell(theme: &ui::Theme) -> Div {
    div()
        .h(theme.topbar_item_height)
        .px(theme.topbar_item_padding)
        .flex()
        .items_center()
        .gap(theme.spacing)
        .rounded(theme.radius_control)
}

fn glyph(theme: &ui::Theme, glyph: &'static str) -> Div {
    div()
        .font_family(ui::ICON_FONT)
        .text_size(theme.topbar_icon_size)
        .child(glyph)
}

fn in_background(cx: &App, work: impl FnOnce() + Send + 'static) {
    cx.background_executor()
        .spawn(async move { work() })
        .detach();
}

fn launch(target: AppTarget, cx: &App) {
    in_background(cx, move || {
        if let Err(error) = platform::launch::launch(&target) {
            tracing::warn!(%error, ?target, "cannot start");
        }
    });
}

impl TopBarView {
    pub fn new(
        surface: Option<SurfaceHandle>,
        desktop: Entity<Desktop>,
        system: Entity<SystemStatus>,
        screen: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> Self {
        let bar = cx.global::<Resources>().config.topbar.clone();
        let mut tasks = vec![Self::watch_clock(cx), Self::watch_bluetooth(cx)];
        if let Some(surface) = surface {
            if bar.auto_hide {
                tasks.push(Self::place_without_space(surface, screen, cx));
                tasks.push(Self::watch_pointer(surface, screen, cx));
            } else {
                tasks.push(Self::reserve_space(surface, cx));
            }
        }
        let tray = bar_tray::model(cx);
        let mut subscriptions = vec![
            cx.observe(&desktop, |this, _, cx| this.follow(cx)),
            cx.observe(&system, |_, _, cx| cx.notify()),
            // The overview or the launcher opens or closes.
            cx.observe_global::<Shell>(|this, cx| this.follow(cx)),
            // The settings choose what the bar shows.
            cx.observe_global::<Resources>(|this, cx| {
                this.now = Self::moment(cx);
                cx.notify();
            }),
        ];
        subscriptions.extend(
            tray.iter()
                .map(|state| cx.observe(state, |_, _, cx| cx.notify())),
        );
        let mut this = Self {
            desktop,
            system,
            surface,
            screen,
            program: None,
            names: HashMap::new(),
            now: Self::moment(cx),
            hidden: false,
            auto_hide: bar.auto_hide,
            near: false,
            popup: None,
            generation: 0,
            scrolled: 0.0,
            tray,
            bluetooth: None,
            _subscriptions: subscriptions,
            _tasks: tasks,
        };
        this.follow(cx);
        this
    }

    /// The date and time as the settings ask for them.
    fn moment(cx: &App) -> Now {
        let bar = &cx.global::<Resources>().config.topbar;
        let date = match bar.date {
            DateStyle::Short => DateFormat::Short,
            DateStyle::Numeric => DateFormat::Numeric,
            DateStyle::Hidden => DateFormat::Hidden,
        };
        clock::now_with(date, bar.seconds)
    }

    /// The bar over the top of the screen, which reserves no room.
    fn place_without_space(
        surface: SurfaceHandle,
        screen: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let height = f32::from(cx.global::<ui::Theme>().topbar_height);
        cx.foreground_executor().spawn(async move {
            let (x, y) = (f32::from(screen.origin.x), f32::from(screen.origin.y));
            let applied = surface.apply_bar(x, y, screen.size.width.into(), height);
            if let Err(error) = applied {
                tracing::warn!(%error, "cannot style the top bar");
            }
        })
    }

    /// Looks at the pointer: a bar that hides comes back for the top edge.
    fn watch_pointer(
        surface: SurfaceHandle,
        screen: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POINTER_POLL).await;
                let pointer = surface.pointer();
                let updated = this.update(cx, |this, cx| {
                    let height = f32::from(cx.global::<ui::Theme>().topbar_height);
                    let (left, top) = (f32::from(screen.origin.x), f32::from(screen.origin.y));
                    let width = f32::from(screen.size.width);
                    let near = pointer.is_some_and(|(x, y)| {
                        let reach = if this.hidden { EDGE } else { height };
                        x >= left && x < left + width && y < top + reach
                    });
                    this.near = near;
                    // Also when a menu was closed meanwhile.
                    this.follow(cx);
                });
                if updated.is_err() {
                    break;
                }
            }
        })
    }

    /// Keeps maximized windows below the bar.
    fn reserve_space(surface: SurfaceHandle, cx: &mut Context<Self>) -> Task<()> {
        let (sender, receiver) = async_channel::unbounded();
        appbar::watch(surface, move |event| {
            // Unbounded, so this never blocks the window procedure.
            let _ = sender.try_send(event);
        });
        platform::cleanup::add(move || appbar::release(surface));
        let height = f32::from(cx.global::<ui::Theme>().topbar_height);

        // The spawned task runs outside GPUI updates, as window messages require.
        cx.foreground_executor().spawn(async move {
            let mut event = Some(ShellEvent::PositionChanged);
            while let Some(current) = event {
                if current == ShellEvent::ShellRestarted {
                    appbar::release(surface);
                }
                let strip = appbar::reserve(surface, Edge::Top, height);
                if let Err(error) = surface.apply_bar(strip.x, strip.top, strip.width, height) {
                    tracing::warn!(%error, "cannot style the top bar");
                }
                event = receiver.recv().await.ok().map(|first| {
                    appbar::coalesce(first, std::iter::from_fn(|| receiver.try_recv().ok()))
                });
            }
        })
    }

    fn watch_bluetooth(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let wanted = this
                    .update(cx, |_, cx| {
                        cx.global::<Resources>().config.topbar.bluetooth != Indicator::Never
                    })
                    .unwrap_or(false);
                if wanted {
                    let found = cx
                        .background_executor()
                        .spawn(async {
                            let on = platform::radios::bluetooth()?;
                            let device = platform::bluetooth::paired()
                                .ok()
                                .and_then(|devices| devices.into_iter().find(|d| d.connected))
                                .map(|device| device.name);
                            Some((on, device))
                        })
                        .await;
                    let updated = this.update(cx, |this, cx| {
                        if this.bluetooth != found {
                            this.bluetooth = found;
                            cx.notify();
                        }
                    });
                    if updated.is_err() {
                        break;
                    }
                }
                cx.background_executor().timer(BLUETOOTH_POLL).await;
            }
        })
    }

    fn watch_clock(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let seconds = this
                    .update(cx, |_, cx| cx.global::<Resources>().config.topbar.seconds)
                    .unwrap_or(false);
                let wait = if seconds {
                    clock::millis_to_next_second()
                } else {
                    clock::millis_to_next_minute().min(CLOCK_CHECK)
                };
                cx.background_executor()
                    .timer(Duration::from_millis(wait))
                    .await;
                let updated = this.update(cx, |this, cx| {
                    let now = Self::moment(cx);
                    if now != this.now {
                        this.now = now;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let snapshot = &self.desktop.read(cx).snapshot;
        let program = active_program(snapshot);
        // Under a full screen window, and while the overview or the launcher
        // covers the screen, the bar stays out of the way.
        let away = self.auto_hide && !self.near && self.popup.is_none();
        let covered =
            snapshot.fullscreen || shell::overview_visible(cx) || shell::launcher_visible(cx);
        let hide = covered || away;

        if hide != self.hidden {
            self.hidden = hide;
            self.close_popup(cx);
            if let Some(surface) = self.surface {
                let theme = cx.global::<ui::Theme>().clone();
                // Out of the way for the pointer it slides; under something else
                // it just goes.
                let slide = self.auto_hide && !covered;
                let at = (
                    f32::from(self.screen.origin.x),
                    f32::from(self.screen.origin.y),
                );
                let offset = -f32::from(theme.topbar_height);
                cx.foreground_executor()
                    .spawn(async move {
                        match (slide, hide) {
                            (true, true) => crate::motion::slide_out(surface, at, offset, &theme),
                            (true, false) => crate::motion::slide_in(surface, at, offset, &theme),
                            (false, _) => surface.set_visible(!hide),
                        }
                    })
                    .detach();
            }
        }
        if program != self.program {
            self.program = program;
            self.load_name(cx);
            cx.notify();
        }
    }

    fn load_name(&mut self, cx: &mut Context<Self>) {
        let Some((key, target)) = self.program.clone() else {
            return;
        };
        if self.names.contains_key(&key) {
            return;
        }
        // Empty until known, so it is asked for only once.
        self.names.insert(key.clone(), SharedString::default());
        cx.spawn(async move |this, cx| {
            let name = cx
                .background_executor()
                .spawn(async move { platform::icons::display_name(&target) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.names.insert(key, name.unwrap_or_default().into());
                cx.notify();
            });
        })
        .detach();
    }

    fn program_name(&self) -> SharedString {
        match &self.program {
            Some((key, _)) => self.names.get(key).cloned().unwrap_or_default(),
            None => strings::get().desktop.into(),
        }
    }

    fn close_popup(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        if let Some((_, window)) = self.popup.take() {
            cx.defer(move |cx| popup::close(window, cx));
        }
    }

    /// Closes what is open. Returns false when that was this very popup, so
    /// that a second click on an item only closes it.
    fn wants(&mut self, kind: Popup, cx: &mut Context<Self>) -> bool {
        let open = self.popup.is_some_and(|(current, window)| {
            current == kind
                && cx.windows().contains(&window)
                && !crate::motion::is_closing(window, cx)
        });
        self.close_popup(cx);
        !open
    }

    /// Remembers the popup once it exists.
    fn keep(
        &mut self,
        kind: Popup,
        opening: Task<anyhow::Result<AnyWindowHandle>>,
        cx: &mut Context<Self>,
    ) {
        let generation = self.generation;
        cx.spawn(async move |this, cx| match opening.await {
            Ok(window) => {
                let stale = this
                    .update(cx, |this, _| {
                        let current = this.generation == generation;
                        if current {
                            this.popup = Some((kind, window));
                        }
                        !current
                    })
                    .unwrap_or(true);
                if stale {
                    cx.update(|cx| popup::close(window, cx));
                }
            }
            Err(error) => tracing::warn!(%error, "cannot open a popup"),
        })
        .detach();
    }

    /// Opens a menu under the bar and calls `picked` with the chosen item. The
    /// active window gets the focus back after Escape.
    fn open_menu<A: Clone + 'static>(
        &mut self,
        kind: Popup,
        rows: Vec<Row<A>>,
        left: Pixels,
        picked: impl FnOnce(&mut Self, A, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let active = self.desktop.read(cx).snapshot.foreground;
        let top = cx.global::<ui::Theme>().topbar_height;
        let bar = cx.weak_entity();
        let on_close = move |closed, cx: &mut App| {
            let _ = bar.update(cx, |this, cx| {
                this.popup = None;
                match closed {
                    Closed::Picked(action) => picked(this, action, cx),
                    Closed::Escaped => {
                        if let Some(active) = active {
                            window_ops::focus(active);
                        }
                    }
                    Closed::Deactivated => {}
                }
            });
        };
        let opening = menu::open(
            rows,
            Placement::Below { left, top },
            self.screen,
            on_close,
            cx,
        );
        self.keep(kind, opening, cx);
    }

    fn open_system_menu(
        &mut self,
        rows: Vec<Row<SystemAction>>,
        left: Pixels,
        cx: &mut Context<Self>,
    ) {
        let picked = move |this: &mut Self, action, cx: &mut Context<Self>| {
            this.perform_system(action, left, cx);
        };
        self.open_menu(Popup::System, rows, left, picked, cx);
    }

    fn perform_system(&mut self, action: SystemAction, left: Pixels, cx: &mut Context<Self>) {
        let uri = |uri: &str| AppTarget::Uri { uri: uri.into() };
        match action {
            SystemAction::About => launch(uri("ms-settings:about"), cx),
            SystemAction::Settings => launch(uri("ms-settings:"), cx),
            SystemAction::ShellSettings => cx.defer(crate::settings::open),
            SystemAction::TaskManager => launch(
                AppTarget::Path {
                    path: power::system_program("Taskmgr.exe"),
                },
                cx,
            ),
            SystemAction::Sleep => cx
                .spawn(async move |_, cx| {
                    cx.background_executor().timer(SLEEP_DELAY).await;
                    cx.background_executor()
                        .spawn(async move { power::sleep() })
                        .await;
                })
                .detach(),
            SystemAction::Lock => in_background(cx, || {
                if let Err(error) = power::lock() {
                    tracing::warn!(%error, "cannot lock");
                }
            }),
            SystemAction::Ask(action) => {
                self.generation += 1;
                self.open_system_menu(menus::confirm_rows(action), left, cx);
            }
            SystemAction::Confirm(action) => in_background(cx, move || {
                if let Err(error) = power::run(action) {
                    tracing::warn!(%error, ?action, "cannot end the session");
                }
            }),
            SystemAction::Cancel => {}
        }
    }

    fn open_program_menu(&mut self, left: Pixels, cx: &mut Context<Self>) {
        let desktop = self.desktop.read(cx);
        let snapshot = &desktop.snapshot;
        let active = snapshot.foreground;
        // Windows the user restored since are no longer ours to bring back.
        let back = desktop.hidden.iter().any(|id| {
            snapshot
                .windows
                .iter()
                .any(|window| window.id == *id && window.minimized && window.on_current_desktop)
        });
        let key = self.program.as_ref().map(|(key, _)| key.clone());
        let config = &cx.global::<Resources>().config;
        let rows = menus::app_rows(key.is_some(), back, config);
        if rows.is_empty() {
            return;
        }
        let picked = move |this: &mut Self, action: AppAction, cx: &mut Context<Self>| {
            app_actions::perform(&this.desktop, action, key.as_deref(), cx);
            // The program in use stays in front.
            match (action, active) {
                (AppAction::HideOthers, Some(active)) => window_ops::focus(active),
                // Restoring happens later and activates every window.
                (AppAction::ShowAll, Some(active)) => cx
                    .spawn(async move |_, cx| {
                        cx.background_executor().timer(RESTORE_SETTLE).await;
                        window_ops::focus(active);
                    })
                    .detach(),
                _ => {}
            }
        };
        self.open_menu(Popup::Program, rows, left, picked, cx);
    }

    fn open_desktop_menu(&mut self, left: Pixels, cx: &mut Context<Self>) {
        let rows = menus::desktop_rows(
            &self.desktop.read(cx).desktops,
            &cx.global::<Resources>().config,
        );
        let picked = |_: &mut Self, action, _: &mut Context<Self>| match action {
            DesktopAction::Switch(desktop) => desktops::switch(desktop),
            DesktopAction::Create => desktops::create(),
            DesktopAction::Close(desktop) => desktops::remove(desktop),
        };
        self.open_menu(Popup::Desktops, rows, left, picked, cx);
    }

    /// A dot for each desktop, shown when there is more than one.
    fn desktop_dots(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let desktops = &self.desktop.read(cx).desktops;
        let (count, current) = (desktops.desktops.len(), desktops.current);
        if count < 2 {
            return None;
        }
        let theme = cx.global::<ui::Theme>();
        let hover_bg = theme.hover_bg;
        let padding = theme.topbar_padding;
        let dots = (0..count).map(|index| {
            let color = if index == current {
                theme.accent
            } else {
                theme.separator
            };
            div()
                .size(theme.desktop_dot_size)
                .rounded(theme.desktop_dot_size / 2.)
                .bg(color)
        });
        let dots: Vec<Div> = dots.collect();
        Some(
            cell(theme)
                .id("desktops")
                .hover(move |style| style.bg(hover_bg))
                .children(dots)
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    if this.wants(Popup::Desktops, cx) {
                        this.open_desktop_menu(event.position().x - padding, cx);
                    }
                })),
        )
    }

    fn open_layout_menu(&mut self, left: Pixels, cx: &mut Context<Self>) {
        // The bar does not take the focus, so this is the user's window.
        let Some(window) = keyboard::target().or(self.desktop.read(cx).snapshot.foreground) else {
            return;
        };
        let current = self.system.read(cx).status.layout.clone();
        let rows: Vec<Row<Layout>> = keyboard::installed()
            .into_iter()
            .map(|layout| Row::Choice {
                label: layout.name.clone().into(),
                checked: current.as_ref() == Some(&layout),
                action: layout,
            })
            .collect();
        let picked = move |_: &mut Self, layout: Layout, _: &mut Context<Self>| {
            window_ops::focus(window);
            keyboard::switch(window, &layout);
        };
        self.open_menu(Popup::Layout, rows, left, picked, cx);
    }

    /// The panel replaces whatever the bar has open.
    fn open_quick_settings(&mut self, cx: &mut Context<Self>) {
        self.close_popup(cx);
        cx.defer(quick_settings::toggle);
    }

    fn open_volume(&mut self, center: Pixels, cx: &mut Context<Self>) {
        let theme = cx.global::<ui::Theme>();
        let (width, height) = (theme.volume_popup_width, theme.volume_popup_height);
        let placement = Placement::Below {
            left: center - width / 2.,
            top: theme.topbar_height,
        };
        let bounds = popup::bounds(placement, width, height, theme.menu_gap, self.screen);
        let system = self.system.clone();
        let opening = popup::open(
            bounds,
            self.screen,
            popup::Way::Drop,
            move |window, cx| VolumeView::new(system, window, cx),
            cx,
        );
        self.keep(Popup::Volume, opening, cx);
    }

    /// Opens the popup of the background icons from a shortcut, near the right
    /// end of the bar.
    pub fn open_tray_here(&mut self, cx: &mut Context<Self>) {
        let has_icons = self
            .tray
            .as_ref()
            .is_some_and(|state| !state.read(cx).icons.is_empty());
        if !has_icons || !cx.global::<Resources>().config.topbar.tray {
            return;
        }
        if self.wants(Popup::Tray, cx) {
            let right = self.screen.origin.x + self.screen.size.width - gpui::px(120.);
            self.open_tray(right, cx);
        }
    }

    /// Opens the popup of the background icons under the arrow.
    fn open_tray(&mut self, center: Pixels, cx: &mut Context<Self>) {
        let Some(state) = self.tray.clone() else {
            return;
        };
        let theme = cx.global::<ui::Theme>();
        let shown = cx.global::<Resources>().config.topbar.tray_shown.clone();
        let (width, height) = TrayView::size(state.read(cx), &shown, theme);
        let placement = Placement::Below {
            left: center - width / 2.,
            top: theme.topbar_height,
        };
        let bounds = popup::bounds(placement, width, height, theme.menu_gap, self.screen);
        let opening = popup::open(
            bounds,
            self.screen,
            popup::Way::Drop,
            move |window, cx| TrayView::new(state, window, cx),
            cx,
        );
        self.keep(Popup::Tray, opening, cx);
    }

    /// The icons that stand in the bar, and the arrow that opens the rest.
    fn tray_cells(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(state) = self.tray.clone() else {
            return Vec::new();
        };
        let bar = cx.global::<Resources>().config.topbar.clone();
        if !bar.tray {
            return Vec::new();
        }
        let in_bar: Vec<_> = {
            let (bar_icons, folded) = bar_tray::parts(state.read(cx), &bar.tray_shown);
            if bar_icons.is_empty() && folded.is_empty() {
                return Vec::new();
            }
            bar_icons
                .into_iter()
                .map(|shown| {
                    (
                        shown.icon.key,
                        bar_tray::tip_of(shown),
                        shown.picture.clone(),
                    )
                })
                .collect()
        };
        let theme = cx.global::<ui::Theme>();
        let hover_bg = theme.hover_bg;
        let padding = theme.topbar_padding;
        let mut cells: Vec<AnyElement> = Vec::new();
        for (index, (key, tip, picture)) in in_bar.into_iter().enumerate() {
            let theme = cx.global::<ui::Theme>();
            let size = theme.tray_icon_size;
            let image = match picture {
                Some(image) => gpui::img(image).size(size).into_any_element(),
                None => div().size(size).into_any_element(),
            };
            cells.push(
                cell(theme)
                    .id(("tray-icon", index))
                    .hover(move |style| style.bg(hover_bg))
                    .child(image)
                    .tooltip(move |_, cx| {
                        let tip = tip.clone();
                        cx.new(|_| bar_tray::Tip(tip)).into()
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.close_popup(cx);
                        let kind = if event.click_count() >= 2 {
                            platform::tray::Click::Double
                        } else {
                            platform::tray::Click::Left
                        };
                        bar_tray::click(key, kind);
                    }))
                    .on_aux_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.close_popup(cx);
                        let kind = if event.is_middle_click() {
                            platform::tray::Click::Middle
                        } else {
                            platform::tray::Click::Right
                        };
                        bar_tray::click(key, kind);
                    }))
                    .into_any_element(),
            );
        }
        let theme = cx.global::<ui::Theme>();
        cells.push(
            cell(theme)
                .id("tray")
                .hover(move |style| style.bg(hover_bg))
                .child(glyph(theme, "\u{E70E}"))
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    if this.wants(Popup::Tray, cx) {
                        this.open_tray(event.position().x - padding, cx);
                    }
                }))
                .into_any_element(),
        );
        cells
    }

    fn scroll_volume(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let change = scroll_change(&mut self.scrolled, notches(event.delta));
        let Some(current) = self.system.read(cx).status.volume else {
            return;
        };
        if change == 0 {
            return;
        }
        let percent = (i32::from(current.percent) + change).clamp(0, 100) as u8;
        volume::change_volume(percent, current.muted && change > 0);
        // Taken over at once, so that quick scrolling adds up.
        self.system.update(cx, |system, cx| {
            if let Some(volume) = &mut system.status.volume {
                volume.percent = percent;
            }
            cx.notify();
        });
    }

    fn left_side(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.global::<ui::Theme>();
        let hover_bg = theme.hover_bg;
        let padding = theme.topbar_padding;

        let system = cell(theme)
            .id("system")
            .hover(move |style| style.bg(hover_bg))
            .child(ui::launcher_glyph(theme, theme.topbar_mark_size))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if this.wants(Popup::System, cx) {
                    let rows = menus::system_rows(&cx.global::<Resources>().config);
                    this.open_system_menu(rows, padding, cx);
                }
            }));
        let program = cell(cx.global::<ui::Theme>())
            .id("program")
            .hover(move |style| style.bg(hover_bg))
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.program_name())
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                cx.stop_propagation();
                if this.wants(Popup::Program, cx) {
                    this.open_program_menu(event.position().x - padding, cx);
                }
            }));

        div().flex().items_center().child(system).child(program)
    }

    fn right_side(&self, cx: &mut Context<Self>) -> Div {
        let tray_cells = self.tray_cells(cx);
        let status = self.system.read(cx).status.clone();
        let bar: TopBarConfig = cx.global::<Resources>().config.topbar.clone();
        let theme = cx.global::<ui::Theme>();
        let hover_bg = theme.hover_bg;
        let padding = theme.topbar_padding;
        let network = match status.network {
            Network::Offline => ui::OFFLINE_GLYPH,
            Network::Wifi { bars } => ui::wifi_glyph(bars),
            Network::Wired => ui::ETHERNET_GLYPH,
        };

        let layout = status.layout.filter(|_| bar.layout).map(|layout| {
            cell(theme)
                .id("layout")
                .hover(move |style| style.bg(hover_bg))
                .child(layout.label)
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    if this.wants(Popup::Layout, cx) {
                        this.open_layout_menu(event.position().x - padding, cx);
                    }
                }))
        });
        let theme = cx.global::<ui::Theme>();
        let network = cell(theme)
            .id("network")
            .hover(move |style| style.bg(hover_bg))
            .child(glyph(theme, network))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.open_quick_settings(cx);
            }));
        let theme = cx.global::<ui::Theme>();
        let quick = cell(theme)
            .id("quick-settings")
            .hover(move |style| style.bg(hover_bg))
            .child(glyph(theme, "\u{E9E9}"))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.open_quick_settings(cx);
            }));
        let volume = status.volume.filter(|_| bar.volume).map(|volume| {
            cell(theme)
                .id("volume")
                .hover(move |style| style.bg(hover_bg))
                .child(glyph(theme, ui::volume_glyph(volume.percent, volume.muted)))
                .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    if this.wants(Popup::Volume, cx) {
                        this.open_volume(event.position().x, cx);
                    }
                }))
                .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                    this.scroll_volume(event, cx);
                }))
        });
        let theme = cx.global::<ui::Theme>();
        let bluetooth = self
            .bluetooth
            .clone()
            .filter(|(on, device)| match bar.bluetooth {
                Indicator::Auto => *on && device.is_some(),
                Indicator::Always => true,
                Indicator::Never => false,
            })
            .map(|(on, device)| {
                let name =
                    SharedString::from(device.unwrap_or_else(|| strings::get().bluetooth.into()));
                cell(theme)
                    .id("bluetooth")
                    .hover(move |style| style.bg(hover_bg))
                    .opacity(if on { 1.0 } else { 0.5 })
                    .child(glyph(theme, "\u{E702}"))
                    .tooltip(move |_, cx| {
                        let name = name.clone();
                        cx.new(|_| bar_tray::Tip(name)).into()
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_popup(cx);
                        cx.defer(quick_settings::toggle_bluetooth);
                    }))
            });
        let theme = cx.global::<ui::Theme>();
        let battery = status.battery.filter(|_| bar.battery).map(|battery| {
            cell(theme)
                .child(glyph(
                    theme,
                    ui::battery_glyph(battery.percent, battery.charging),
                ))
                .child(format!("{}%", battery.percent))
        });
        let date =
            (bar.date != DateStyle::Hidden).then(|| cell(theme).child(self.now.date.clone()));
        let time = cell(theme).child(self.now.time.clone());
        let clock = div()
            .id("clock")
            .flex()
            .items_center()
            .rounded(theme.radius_control)
            .hover(move |style| style.bg(hover_bg))
            .children(date)
            .child(time)
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.close_popup(cx);
                cx.defer(notifications::toggle);
            }));

        div()
            .flex()
            .items_center()
            .children(tray_cells)
            .children(layout)
            .children(bluetooth)
            .children(bar.network.then_some(network))
            .children(volume)
            .children(battery)
            .children(bar.quick_settings.then_some(quick))
            .child(clock)
    }
}

impl Render for TopBarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let left = self.left_side(cx);
        let right = self.right_side(cx);
        // The desktops sit in the middle of the bar, whatever the sides hold.
        let middle = self.desktop_dots(cx).map(|dots| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(dots)
        });
        let theme = cx.global::<ui::Theme>();

        div()
            .id("topbar")
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .px(theme.topbar_padding - theme.topbar_item_padding)
            .bg(theme.panel_bg)
            .border_b_1()
            .border_color(theme.panel_border)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .on_click(cx.listener(|this, _, _, cx| this.close_popup(cx)))
            .child(left)
            .children(middle)
            .child(right)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gpui::point;
    use platform::identity::AppIdentity;
    use platform::windows_tracker::{Snapshot, WindowId, WindowInfo};

    use super::*;

    #[test]
    fn the_active_window_names_the_program() {
        let window = WindowInfo {
            id: WindowId::from_raw(1),
            title: "a".into(),
            app: AppIdentity {
                aumid: None,
                exe: Some(PathBuf::from(r"c:\app.exe")),
            },
            minimized: false,
            desktop: None,
            on_current_desktop: true,
        };
        let mut snapshot = Snapshot {
            windows: vec![window],
            ..Snapshot::default()
        };
        assert_eq!(active_program(&snapshot), None);
        snapshot.foreground = Some(WindowId::from_raw(1));
        assert_eq!(
            active_program(&snapshot).map(|(key, _)| key),
            Some(r"run:c:\app.exe".to_owned())
        );
        snapshot.foreground = Some(WindowId::from_raw(2));
        assert_eq!(active_program(&snapshot), None);
    }

    #[test]
    fn scrolling_adds_up_to_volume_steps() {
        let mut pending = 0.0;
        assert_eq!(
            scroll_change(&mut pending, notches(ScrollDelta::Lines(point(0.0, 3.0)))),
            2
        );
        assert_eq!(scroll_change(&mut pending, 0.4), 0);
        assert_eq!(scroll_change(&mut pending, 0.7), 2);
        // Turning round drops the remainder.
        assert_eq!(scroll_change(&mut pending, -1.0), -2);
    }
}
