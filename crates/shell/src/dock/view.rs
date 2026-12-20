use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use config::{AppTarget, DockConfig, DockPosition};
use gpui::{
    Animation, AnimationExt as _, AnyElement, AnyWindowHandle, App, AppContext as _, Bounds,
    ClickEvent, Context, DragMoveEvent, Entity, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement, Pixels, Point, Render, SharedString, StatefulInteractiveElement as _, Styled,
    Subscription, Task, Window, WindowHandle, div, img, px,
};
use platform::appbar::{self, Edge, ShellEvent};
use platform::identity::AppIdentity;
use platform::window_style::SurfaceHandle;
use platform::windows_tracker::{Snapshot, WindowId};

use super::apps::{self, Click, Entry, Kind, Pin, Pinned, State};
use super::folder::{self, Member, Verdict};
use super::glide::{Glide, Going, Item};
use super::layout::{Layout, PADDING, SEPARATOR};
use super::magnify;
use super::previews::{self, Card, Content, PreviewsView};
use super::rows::{Rows, Slot};
use super::{Area, menu, peek, place, place_square, presence, tooltip};
use crate::desktop::Desktop;
use crate::menu::{Closed, Placement};
use crate::{launcher, overview, screens, shell, strings};

const BIN_POLL: Duration = Duration::from_secs(2);
/// A started program that shows no window stops bouncing after this.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(10);
/// How often an auto-hiding dock looks at the pointer.
const POINTER_POLL: Duration = Duration::from_millis(60);
/// How often the icons are moved while they come and go.
const GLIDE_FRAME: Duration = Duration::from_millis(8);
/// The first moments of the dock show its icons as they are found, not coming.
const SETTLE: Duration = Duration::from_millis(2500);
/// How often the icons are looked at for growing under the pointer.
const MAGNIFY_FRAME: Duration = Duration::from_millis(8);
/// How far above the panel the pointer still counts as on the dock.
const MAGNIFY_SLACK: f32 = 6.0;
/// How often the dock is moved while it slides.
const SLIDE_FRAME: Duration = Duration::from_millis(8);
/// Time for a closed menu to give the focus back.
const MENU_CLOSE: Duration = Duration::from_millis(150);

#[derive(Default)]
struct Meta {
    name: SharedString,
    icon: Option<PathBuf>,
}

/// The window previews over an icon.
struct OpenPreviews {
    window: WindowHandle<PreviewsView>,
    key: String,
    /// The icon and the window with the way between them: the pointer may be
    /// anywhere in here. Left, top, right, bottom on the screen.
    keep: (f32, f32, f32, f32),
    /// Since when the pointer has been away.
    away: Option<Instant>,
    _watch: Task<()>,
}

/// What is being dragged along the dock.
struct DraggedApp {
    key: String,
    icon: Option<PathBuf>,
    icon_size: f32,
    slot: f32,
}

/// The icon under the pointer while dragging.
struct DragPreview {
    icon: Option<PathBuf>,
    icon_size: f32,
    slot: f32,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size(px(self.slot))
            .flex()
            .items_center()
            .justify_center()
            .children(
                self.icon
                    .clone()
                    .map(|path| img(path).size(px(self.icon_size))),
            )
    }
}

/// An icon being dragged rests on another.
struct Hold {
    key: String,
    since: Instant,
    /// Rested long enough: letting go makes a folder.
    ready: bool,
}

struct Drag {
    key: String,
    /// Relative to the dock window; negative `y` is above it.
    position: Point<Pixels>,
    reordered: bool,
    hold: Option<Hold>,
}

pub struct DockView {
    config: DockConfig,
    config_path: PathBuf,
    pins: Vec<Pin>,
    /// Numbers the next separator or folder.
    next_id: u32,
    entries: Vec<Entry>,
    rows: Rows,
    snapshot: Snapshot,
    /// Name and icon by entry key, filled in the background.
    meta: HashMap<String, Meta>,
    launching: HashSet<String>,
    bin_icon: Option<PathBuf>,
    bin_empty: bool,
    menu: Option<AnyWindowHandle>,
    drag: Option<Drag>,
    layout: Layout,
    area: Area,
    bounds: Bounds<Pixels>,
    surface: Option<SurfaceHandle>,
    tooltip: Option<AnyWindowHandle>,
    previews: Option<OpenPreviews>,
    hovered: Option<usize>,
    generation: u64,
    /// Whether the dock is meant to be on screen.
    shown: bool,
    /// 0 is in place, 1 is slid below the screen.
    hidden_by: f32,
    slide: Option<Task<()>>,
    desktop: Entity<Desktop>,
    /// Whether the pinned programs can be recognised yet.
    identified: bool,
    /// The windows that were asking for attention when last looked at; none
    /// before the first look, so that old requests do not hop at start.
    attention_seen: Option<HashSet<WindowId>>,
    /// Icons coming and going.
    glide: Glide,
    /// How far the icons have grown under the pointer, 0 to 1, and how much
    /// each cell of the dock is scaled.
    level: f32,
    scales: Vec<f32>,
    /// Before this the icons found are no news.
    ready_at: Instant,
    ticking: Option<Task<()>>,
    _desktop: Subscription,
    _tasks: Vec<Task<()>>,
}

impl DockView {
    pub fn new(
        config: DockConfig,
        config_path: PathBuf,
        area: Area,
        surface: Option<SurfaceHandle>,
        desktop: Entity<Desktop>,
        cx: &mut Context<Self>,
    ) -> Self {
        let pins = apps::pins_of(&config.pinned);
        let entries = apps::merge(&pins, &[], &[]);
        let rows = Rows::of(&entries, config.show_bin);
        let layout = Layout::new(&config, rows.cells(&entries));
        let mut tasks = vec![
            Self::identify_pinned(&config.programs(), cx),
            Self::watch_bin(Self::icon_pixels(&config), cx),
        ];
        if config.magnification
            && let Some(surface) = surface
        {
            tasks.push(Self::watch_magnify(cx));
            // After the window has been styled; the panel is drawn by the view.
            cx.foreground_executor()
                .spawn(async move { surface.without_rounding() })
                .detach();
        }
        if let Some(surface) = surface {
            if config.auto_hide {
                tasks.push(Self::watch_pointer(cx));
            } else {
                tasks.push(Self::reserve_space(
                    surface,
                    config.position,
                    layout.reserved(),
                    cx,
                ));
            }
        }

        let mut this = Self {
            bounds: layout.bounds(area),
            next_id: config.pinned.len() as u32,
            config,
            config_path,
            pins,
            entries,
            rows,
            snapshot: Snapshot::default(),
            meta: HashMap::new(),
            launching: HashSet::new(),
            bin_icon: None,
            bin_empty: true,
            menu: None,
            drag: None,
            layout,
            area,
            surface,
            tooltip: None,
            previews: None,
            hovered: None,
            generation: 0,
            shown: true,
            hidden_by: 0.0,
            slide: None,
            _desktop: cx.observe(&desktop, |this, _, cx| this.follow(cx)),
            desktop,
            identified: false,
            attention_seen: None,
            glide: Glide::default(),
            level: 0.0,
            scales: Vec::new(),
            ready_at: Instant::now() + SETTLE,
            ticking: None,
            _tasks: tasks,
        };
        this.load_missing_meta(cx);
        this.update_presence(cx);
        this
    }

    /// Icons are extracted at physical size; 2x covers scaling up to 200 %.
    fn icon_pixels(config: &DockConfig) -> u32 {
        let largest = if config.magnification {
            config.icon_size.max(config.magnified_size)
        } else {
            config.icon_size
        };
        (largest * 2.0) as u32
    }

    /// Looks at the pointer, and lets the icons grow towards it.
    fn watch_magnify(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(MAGNIFY_FRAME).await;
                if this.update(cx, |this, cx| this.magnify_step(cx)).is_err() {
                    break;
                }
            }
        })
    }

    /// The panel without the room for growing icons, on the screen.
    fn panel_rect(&self) -> (f32, f32, f32, f32) {
        let (x, y) = (
            f32::from(self.bounds.origin.x),
            f32::from(self.bounds.origin.y),
        );
        let (width, height) = (
            f32::from(self.bounds.size.width),
            f32::from(self.bounds.size.height),
        );
        let thick = self.layout.thickness();
        match self.config.position {
            DockPosition::Bottom => (x, y + height - thick, width, thick),
            DockPosition::Left => (x, y, thick, height),
            DockPosition::Right => (x + width - thick, y, thick, height),
        }
    }

    /// One look: the level moves towards the pointer being on the dock, and
    /// every icon is scaled by how close it is.
    fn magnify_step(&mut self, cx: &mut Context<Self>) {
        let Some(surface) = self.surface else {
            return;
        };
        let pointer = surface.pointer();
        let (left, top, width, height) = self.panel_rect();
        let on_dock = pointer.is_some_and(|(x, y)| {
            x >= left - MAGNIFY_SLACK
                && x < left + width + MAGNIFY_SLACK
                && y >= top - MAGNIFY_SLACK
                && y < top + height + MAGNIFY_SLACK
        });
        let wanted = on_dock && self.shown && self.hidden_by == 0.0 && self.drag.is_none();
        if self.level == 0.0 && !wanted {
            return;
        }
        let theme = cx.global::<ui::Theme>();
        let time = cx
            .global::<crate::surfaces::Resources>()
            .config
            .dock
            .magnify_ms;
        let step = if theme.animated {
            MAGNIFY_FRAME.as_secs_f32() / (time.max(1) as f32 / 1000.0)
        } else {
            1.0
        };
        self.level = magnify::approach(self.level, if wanted { 1.0 } else { 0.0 }, step);

        let cells = self.rows.cells(&self.entries);
        // Where the icons stand now, grown as they are, so that the one under
        // the pointer is the one that grows most.
        let (origin, along) = if self.layout.horizontal() {
            (self.bounds.origin.x, pointer.map_or(0.0, |p| p.0))
        } else {
            (self.bounds.origin.y, pointer.map_or(0.0, |p| p.1))
        };
        let mut cursor = f32::from(origin) + super::layout::PADDING;
        let peak = (self.config.magnified_size / self.config.icon_size).max(1.0);
        let reach = self.layout.slot * magnify::REACH_SLOTS;
        let level = self.level;
        let slot = self.layout.slot;
        let scales: Vec<f32> = cells
            .iter()
            .enumerate()
            .map(|(index, cell)| match cell {
                super::layout::Cell::Icon => {
                    let before = self.scales.get(index).copied().unwrap_or(1.0);
                    let extent = slot * before;
                    let center = cursor + extent / 2.0;
                    cursor += extent;
                    magnify::scale(center - along, reach, peak, level)
                }
                super::layout::Cell::Line => {
                    cursor += super::layout::SEPARATOR;
                    1.0
                }
            })
            .collect();
        self.scales = scales;
        self.resize(cx);
        cx.notify();
    }

    /// How much an icon is scaled by growing under the pointer.
    fn scale_of(&self, slot: Slot) -> f32 {
        self.scales
            .get(self.rows.cell_of(slot))
            .copied()
            .unwrap_or(1.0)
    }

    /// Slots more than the icons need, for the icons that have grown.
    fn grown_slots(&self) -> f32 {
        if self.level == 0.0 {
            return 0.0;
        }
        let cells = self.rows.cells(&self.entries);
        self.scales
            .iter()
            .zip(&cells)
            .filter(|(_, cell)| **cell == super::layout::Cell::Icon)
            .map(|(scale, _)| scale - 1.0)
            .sum()
    }

    /// Learns how to recognise the pinned programs. Until then the windows are
    /// not shown, or they would all look unpinned for a moment.
    fn identify_pinned(pinned: &[config::PinnedApp], cx: &mut Context<Self>) -> Task<()> {
        let targets: Vec<AppTarget> = pinned.iter().map(|app| app.target.clone()).collect();
        cx.spawn(async move |this, cx| {
            let identities = cx
                .background_executor()
                .spawn(async move {
                    targets
                        .iter()
                        .map(platform::identity::of_target)
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let programs = this.pins.iter_mut().flat_map(|pin| match pin {
                    Pin::App(app) => vec![app],
                    Pin::Separator(_) => Vec::new(),
                    Pin::Folder(folder) => folder.apps.iter_mut().collect(),
                });
                for (app, identity) in programs.zip(identities) {
                    app.identity = identity;
                }
                this.identified = true;
                this.follow(cx);
            });
        })
    }

    /// Takes over the latest state of the windows.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if !self.identified {
            return;
        }
        self.snapshot = self.desktop.read(cx).snapshot.clone();
        self.refresh(cx);
        self.refresh_previews(cx);
        self.update_presence(cx);
        self.peek_new_attention(cx);
    }

    /// A program newly asking for attention while the dock is hidden: its icon
    /// comes up from the edge for a moment.
    fn peek_new_attention(&mut self, cx: &mut Context<Self>) {
        let now = self.snapshot.attention.clone();
        let Some(seen) = self.attention_seen.replace(now) else {
            return;
        };
        if !self.config.auto_hide || self.shown || self.snapshot.fullscreen {
            return;
        }
        let Some(window) = self.snapshot.attention.iter().find(|id| !seen.contains(id)) else {
            return;
        };
        let Some((index, entry)) = self
            .entries
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.windows.contains(window))
        else {
            return;
        };
        let display = self
            .surface
            .and_then(|surface| surface.monitor())
            .map(|monitor| screens::display_id(&monitor));
        peek::open(
            peek::Peek {
                icon: self.meta.get(&entry.key).and_then(|meta| meta.icon.clone()),
                icon_size: self.config.icon_size,
                slot: self.layout.slot,
                position: self.config.position,
                center: self.slot_center(Slot::App(index)),
                edge: self.screen_edge(),
                lift: self.layout.slot + self.layout.margin,
                display,
                dock: cx.weak_entity(),
                key: entry.key.clone(),
            },
            cx,
        );
    }

    /// Does what a click on the icon of the program does.
    pub fn activate_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(index) = self.entries.iter().position(|entry| entry.key == key) {
            self.activate(Slot::App(index), false, cx);
        }
    }

    /// Keeps maximized windows above the dock, and follows the strip the system
    /// gives it.
    fn reserve_space(
        surface: SurfaceHandle,
        position: DockPosition,
        thickness: f32,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let edge = match position {
            DockPosition::Bottom => Edge::Bottom,
            DockPosition::Left => Edge::Left,
            DockPosition::Right => Edge::Right,
        };
        let (sender, receiver) = async_channel::unbounded();
        appbar::watch(surface, move |event| {
            // Unbounded, so this never blocks the window procedure.
            let _ = sender.try_send(event);
        });
        platform::cleanup::add(move || appbar::release(surface));

        // The spawned task runs outside GPUI updates, as `reserve` requires.
        cx.spawn(async move |this, cx| {
            let mut event = Some(ShellEvent::PositionChanged);
            while let Some(current) = event {
                if current == ShellEvent::ShellRestarted {
                    appbar::release(surface);
                }
                let strip = appbar::reserve(surface, edge, thickness);
                let updated = this.update(cx, |this, cx| {
                    this.area = Area {
                        x: strip.x,
                        y: strip.top,
                        width: strip.width,
                        height: strip.bottom - strip.top,
                    };
                    this.resize(cx);
                });
                if updated.is_err() {
                    break;
                }
                event = receiver.recv().await.ok().map(|first| {
                    appbar::coalesce(first, std::iter::from_fn(|| receiver.try_recv().ok()))
                });
            }
        })
    }

    fn watch_pointer(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POINTER_POLL).await;
                if this
                    .update(cx, |this, cx| this.update_presence(cx))
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    fn update_presence(&mut self, cx: &mut Context<Self>) {
        let Some(surface) = self.surface else {
            return;
        };
        let (mut at_edge, mut over) = (false, false);
        if self.config.auto_hide
            && let Some(pointer) = surface.pointer()
        {
            let position = self.config.position;
            let area = (self.area.x, self.area.right(), self.area.bottom());
            at_edge = presence::at_edge(position, pointer, area);
            over = self.shown
                && presence::over_dock(
                    position,
                    pointer,
                    (
                        self.bounds.origin.x.into(),
                        self.bounds.origin.y.into(),
                        self.bounds.size.width.into(),
                        self.bounds.size.height.into(),
                    ),
                );
        }
        let conditions = presence::Conditions {
            auto_hide: self.config.auto_hide,
            fullscreen: self.snapshot.fullscreen,
            pointer_at_edge: at_edge,
            pointer_over_dock: over,
            busy: self.menu_open(cx)
                || self.previews.is_some()
                || self.drag.is_some()
                || shell::launcher_visible(cx)
                || shell::overview_visible(cx),
        };
        let shown = presence::shown(conditions);
        if shown != self.shown {
            tracing::debug!(
                shown,
                because = presence::reason(conditions),
                "the dock moves"
            );
            self.shown = shown;
            if !shown {
                self.hide_tooltip(cx);
            }
            self.start_slide(surface, cx);
        }
    }

    fn menu_open(&mut self, cx: &mut Context<Self>) -> bool {
        if self.menu.is_some_and(|menu| {
            !cx.windows().contains(&menu) || crate::motion::is_closing(menu, cx)
        }) {
            self.menu = None;
        }
        self.menu.is_some()
    }

    /// Slides towards the wanted state, from wherever the dock is now.
    fn start_slide(&mut self, surface: SurfaceHandle, cx: &mut Context<Self>) {
        let target = if self.shown { 0.0 } else { 1.0 };
        let from = self.hidden_by;
        let duration = cx
            .global::<ui::Theme>()
            .slide_duration
            .as_secs_f32()
            .max(0.001);
        self.slide = Some(cx.spawn(async move |this, cx| {
            if target == 0.0 {
                surface.set_visible(true);
            }
            let began = std::time::Instant::now();
            loop {
                let t = (began.elapsed().as_secs_f32() / duration).min(1.0);
                // Fast at first, then settling.
                let eased = 1.0 - (1.0 - t).powi(3);
                let Ok(()) = this.update(cx, |this, _| {
                    this.hidden_by = from + (target - from) * eased;
                }) else {
                    return;
                };
                // Moving sends messages to the window, so do it outside updates.
                let Ok((x, y)) = this.read_with(cx, |this, _| this.slid_origin()) else {
                    return;
                };
                surface.move_to(x, y);
                if t >= 1.0 {
                    break;
                }
                cx.background_executor().timer(SLIDE_FRAME).await;
            }
            if target == 1.0 {
                surface.set_visible(false);
            }
        }));
    }

    /// Where the window is now, between its place and out of the screen.
    fn slid_origin(&self) -> (f32, f32) {
        let x: f32 = self.bounds.origin.x.into();
        let y: f32 = self.bounds.origin.y.into();
        self.layout.slid((x, y), self.area, self.hidden_by)
    }

    /// The coordinate of the screen edge the dock stands at.
    fn screen_edge(&self) -> f32 {
        match self.config.position {
            DockPosition::Bottom => self.area.bottom(),
            DockPosition::Left => self.area.x,
            DockPosition::Right => self.area.right(),
        }
    }

    /// Where an icon's middle is along the edge, on the screen.
    fn slot_center(&self, slot: Slot) -> f32 {
        let origin = if self.layout.horizontal() {
            self.bounds.origin.x
        } else {
            self.bounds.origin.y
        };
        f32::from(origin) + self.layout.center(self.rows.cell_of(slot))
    }

    /// Rebuilds the icons from the pinned programs and the open windows.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let entries = apps::merge(&self.pins, &self.entries, &self.snapshot.windows);
        let moved = entries.len() != self.entries.len()
            || entries
                .iter()
                .zip(&self.entries)
                .any(|(new, old)| new.key != old.key);
        let now = Instant::now();
        let animated = cx.global::<ui::Theme>().animated;
        if animated && now >= self.ready_at && self.drag.is_none() {
            self.glide.note(&self.entries, &entries, now);
        }
        self.entries = entries;
        self.rows = Rows::of(&self.entries, self.config.show_bin);
        for entry in &self.entries {
            if !entry.windows.is_empty() {
                self.launching.remove(&entry.key);
            }
        }
        if moved {
            self.hide_tooltip(cx);
            self.load_missing_meta(cx);
            self.resize(cx);
            self.start_gliding(cx);
        }
        cx.notify();
    }

    /// Keeps the icons moving until they have all arrived.
    fn start_gliding(&mut self, cx: &mut Context<Self>) {
        if self.ticking.is_some() || self.glide.going().is_empty() && !self.glide_pending() {
            return;
        }
        self.ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(GLIDE_FRAME).await;
                let Ok(more) = this.update(cx, |this, cx| this.glide_step(cx)) else {
                    return;
                };
                if !more {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| this.ticking = None);
        }));
    }

    fn glide_pending(&self) -> bool {
        let now = Instant::now();
        let time = Duration::from_secs(1);
        self.entries
            .iter()
            .any(|entry| self.glide.fraction(&entry.key, now, time) < 1.0)
    }

    /// One frame of the icons coming and going.
    fn glide_step(&mut self, cx: &mut Context<Self>) -> bool {
        let time = cx.global::<ui::Theme>().motion_open;
        let more = self.glide.active(Instant::now(), time);
        self.resize(cx);
        cx.notify();
        more
    }

    /// How much of its slot an icon has while it comes.
    fn slot_fraction(&self, key: &str, cx: &App) -> f32 {
        let time = cx.global::<ui::Theme>().motion_open;
        self.glide.fraction(key, Instant::now(), time)
    }

    /// An icon narrowed to `fraction` of its slot, fading with it.
    fn narrowed(&self, icon: AnyElement, fraction: f32) -> AnyElement {
        let (long, short) = (px(self.layout.slot * fraction), px(self.layout.slot));
        let (width, height) = if self.layout.horizontal() {
            (long, short)
        } else {
            (short, long)
        };
        div()
            .w(width)
            .h(height)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .opacity(fraction)
            .child(icon)
            .into_any_element()
    }

    /// An icon that has left, shrinking where it stood. It takes no clicks.
    fn ghost(&self, going: &Going, cx: &App) -> AnyElement {
        let time = cx.global::<ui::Theme>().motion_open;
        let fraction = self.glide.remaining(going, Instant::now(), time);
        let icon = self
            .meta
            .get(&going.entry.key)
            .and_then(|meta| meta.icon.clone());
        let size = px(self.layout.slot);
        let picture = div()
            .size(size)
            .flex()
            .items_center()
            .justify_center()
            .children(icon.map(|path| img(path).size(px(self.config.icon_size))));
        self.narrowed(picture.into_any_element(), fraction)
    }

    fn resize(&mut self, cx: &mut Context<Self>) {
        let time = cx.global::<ui::Theme>().motion_open;
        let slack = self.glide.slack(Instant::now(), time) + self.grown_slots();
        let headroom = if self.level > 0.0 {
            let tallest = self.scales.iter().copied().fold(1.0_f32, f32::max);
            self.layout.slot * (tallest - 1.0)
        } else {
            0.0
        };
        let cells = self.rows.cells(&self.entries);
        self.layout = Layout::new(&self.config, cells)
            .with_slack(slack)
            .with_headroom(headroom);
        let bounds = self.layout.bounds(self.area);
        if bounds != self.bounds {
            self.bounds = bounds;
            if let Some(surface) = self.surface {
                let (x, y) = self.slid_origin();
                let size = bounds.size;
                if self.ticking.is_some() || self.level > 0.0 {
                    // Every frame: one move, no styling.
                    let (width, height) = (size.width.into(), size.height.into());
                    cx.foreground_executor()
                        .spawn(async move { surface.reframe(x, y, width, height) })
                        .detach();
                } else {
                    let bounds = Bounds::new(gpui::point(px(x), px(y)), size);
                    if self.config.magnification {
                        place_square(surface, bounds, cx);
                    } else {
                        place(surface, bounds, cx);
                    }
                }
            }
        }
    }

    fn load_missing_meta(&mut self, cx: &mut Context<Self>) {
        let size = Self::icon_pixels(&self.config);
        // The programs on show, and those inside folders.
        let mut wanted: Vec<(String, AppTarget, Option<String>)> = Vec::new();
        for entry in self.entries.iter().filter(|entry| entry.kind == Kind::App) {
            let name = self
                .pins
                .iter()
                .flat_map(Pin::programs)
                .find(|app| entry.pinned && app.target == entry.target)
                .and_then(|app| app.name.clone());
            wanted.push((entry.key.clone(), entry.target.clone(), name));
        }
        for pin in &self.pins {
            if let Pin::Folder(folder) = pin {
                for app in &folder.apps {
                    let key = apps::pin_key(&app.target);
                    wanted.push((key, app.target.clone(), app.name.clone()));
                }
            }
        }
        for (key, target, custom_name) in wanted {
            if self.meta.contains_key(&key) {
                continue;
            }
            let meta = Meta {
                name: custom_name.unwrap_or_default().into(),
                icon: None,
            };
            self.meta.insert(key.clone(), meta);

            cx.spawn(async move |this, cx| {
                let (name, icon) = cx
                    .background_executor()
                    .spawn(async move {
                        let icon = platform::icons::app_icon(&target, size)
                            .inspect_err(|error| tracing::warn!(%error, ?target, "no icon"))
                            .ok();
                        (platform::icons::display_name(&target), icon)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    let meta = this.meta.entry(key).or_default();
                    if meta.name.is_empty() {
                        meta.name = name.unwrap_or_default().into();
                    }
                    meta.icon = icon;
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn watch_bin(size: u32, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let (empty, icon) = cx
                    .background_executor()
                    .spawn(async move {
                        let empty = platform::recycle_bin::is_empty();
                        let icon = platform::icons::recycle_bin_icon(empty, size)
                            .inspect_err(|error| tracing::warn!(%error, "no bin icon"))
                            .ok();
                        (empty, icon)
                    })
                    .await;
                let updated = this.update(cx, |this, cx| {
                    this.bin_empty = empty;
                    if this.bin_icon != icon {
                        this.bin_icon = icon;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
                cx.background_executor().timer(BIN_POLL).await;
            }
        })
    }

    /// Whether the icon of a slot is still there: handlers of an icon that has
    /// gone since it was drawn must do nothing.
    fn exists(&self, slot: Slot) -> bool {
        match slot {
            Slot::App(index) => index < self.entries.len(),
            _ => true,
        }
    }

    fn name_of(&self, slot: Slot) -> SharedString {
        if !self.exists(slot) {
            return SharedString::default();
        }
        match slot {
            Slot::Launcher => strings::get().start.into(),
            Slot::App(index) if self.entries[index].kind == Kind::Folder => {
                match self.folder(&self.entries[index].key) {
                    Some(folder) if !folder.name.is_empty() => folder.name.clone().into(),
                    _ => strings::get().new_folder.into(),
                }
            }
            Slot::App(index) => self
                .meta
                .get(&self.entries[index].key)
                .map(|meta| meta.name.clone())
                .unwrap_or_default(),
            Slot::Bin => strings::get().recycle_bin.into(),
        }
    }

    fn hover(&mut self, slot: Slot, hovered: bool, cx: &mut Context<Self>) {
        if self.drag.is_some() || !self.exists(slot) {
            return;
        }
        let index = self.rows.cell_of(slot);
        if !hovered {
            // The next slot may report "entered" before this one reports "left".
            // Previews stay while the pointer is on the way to them.
            if self.hovered == Some(index) && self.previews.is_none() {
                self.hide_tooltip(cx);
            }
            return;
        }
        let switching = self.previews.is_some();
        self.hide_tooltip(cx);
        self.hovered = Some(index);
        let settings = &cx.global::<crate::surfaces::Resources>().config.dock;
        let (shown, delay) = (settings.tooltips, settings.tooltip_delay_ms);
        let delay = Duration::from_millis(u64::from(delay));
        if self.previewing(slot, cx) {
            // Moving from one icon to the next shows theirs at once.
            let delay = if switching { Duration::ZERO } else { delay };
            self.show_previews_later(slot, delay, cx);
            return;
        }
        let name = self.name_of(slot);
        if name.is_empty() || !shown {
            return;
        }
        let anchor = self.anchor_of(slot);
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let current = |this: &Self| this.generation == generation;
            if !this.read_with(cx, |this, _| current(this)).unwrap_or(false) {
                return;
            }
            let opening = cx.update(|cx| tooltip::open(name, anchor, cx));
            let window: AnyWindowHandle = match opening.await {
                Ok(window) => window.into(),
                Err(error) => {
                    tracing::warn!(%error, "cannot open tooltip");
                    return;
                }
            };
            // The pointer may have left while the window was being created.
            let kept = this
                .update(cx, |this, _| {
                    let keep = current(this);
                    if keep {
                        this.tooltip = Some(window);
                    }
                    keep
                })
                .unwrap_or(false);
            if !kept {
                cx.update(|cx| tooltip::close(window, cx));
            }
        })
        .detach();
    }

    /// Whether the icon shows its windows over it.
    fn previewing(&self, slot: Slot, cx: &App) -> bool {
        let Slot::App(index) = slot else {
            return false;
        };
        if !self.exists(slot) {
            return false;
        }
        let entry = &self.entries[index];
        cx.global::<crate::surfaces::Resources>()
            .config
            .dock
            .thumbnails
            && entry.kind == Kind::App
            && !entry.windows.is_empty()
    }

    /// The windows of the program of an entry, for the previews.
    fn cards_of(&self, index: usize, cx: &App) -> Vec<Card> {
        let most = cx.global::<ui::Theme>().preview_max_cards;
        self.entries[index]
            .windows
            .iter()
            .filter_map(|&id| self.snapshot.windows.iter().find(|w| w.id == id))
            .take(most)
            .map(|window| Card {
                id: window.id,
                title: window.title.clone().into(),
                minimized: window.minimized,
                active: self.snapshot.foreground == Some(window.id),
            })
            .collect()
    }

    /// The screen the dock is on.
    fn screen(&self, cx: &App) -> Bounds<Pixels> {
        self.surface
            .and_then(|surface| surface.monitor())
            .map(|monitor| screens::bounds(&monitor))
            .or_else(|| cx.primary_display().map(|display| display.bounds()))
            .unwrap_or_default()
    }

    /// Where the previews of an icon go, how big they are, and where the
    /// pointer may be while they stay.
    fn previews_frame(
        &self,
        slot: Slot,
        count: usize,
        cx: &App,
    ) -> (previews::Plan, Bounds<Pixels>, (f32, f32, f32, f32)) {
        let theme = cx.global::<ui::Theme>();
        let screen = self.screen(cx);
        let plan = previews::window_size(count, screen, theme);
        let along = self.slot_center(slot);
        let at = previews::place(
            self.bounds,
            self.config.position,
            along,
            (plan.width, plan.height),
            theme.preview_gap.into(),
            screen,
        );
        let bounds = previews::bounds_at(at, plan);
        let (dock_x, dock_y) = (
            f32::from(self.bounds.origin.x),
            f32::from(self.bounds.origin.y),
        );
        let (dock_w, dock_h) = (
            f32::from(self.bounds.size.width),
            f32::from(self.bounds.size.height),
        );
        let half = self.layout.slot / 2.0;
        let icon = if self.layout.horizontal() {
            (along - half, dock_y, along + half, dock_y + dock_h)
        } else {
            (dock_x, along - half, dock_x + dock_w, along + half)
        };
        let keep = (
            icon.0.min(at.0),
            icon.1.min(at.1),
            icon.2.max(at.0 + plan.width),
            icon.3.max(at.1 + plan.height),
        );
        (plan, bounds, keep)
    }

    /// Shows the windows of an icon after `delay`, if the pointer stays.
    fn show_previews_later(&mut self, slot: Slot, delay: Duration, cx: &mut Context<Self>) {
        let generation = self.generation;
        let Slot::App(index) = slot else {
            return;
        };
        let key = self.entries[index].key.clone();
        cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let wanted = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return None;
                }
                let index = this.entries.iter().position(|entry| entry.key == key)?;
                let cards = this.cards_of(index, cx);
                if cards.is_empty() {
                    return None;
                }
                let (plan, bounds, keep) = this.previews_frame(Slot::App(index), cards.len(), cx);
                let step = f32::from(cx.global::<ui::Theme>().motion_offset);
                let offset = match this.config.position {
                    DockPosition::Bottom => (0.0, step),
                    DockPosition::Left => (-step, 0.0),
                    DockPosition::Right => (step, 0.0),
                };
                let icon = this.meta.get(&key).and_then(|meta| meta.icon.clone());
                Some((Content { cards, icon }, plan, bounds, offset, keep))
            });
            let Ok(Some((content, plan, bounds, offset, keep))) = wanted else {
                return;
            };
            let dock = this.clone();
            let opening = cx.update(|cx| previews::open(content, plan, bounds, offset, dock, cx));
            let window = match opening.await {
                Ok(window) => window,
                Err(error) => {
                    tracing::warn!(%error, "cannot open the previews");
                    return;
                }
            };
            // The pointer may have left while the window was being created.
            let kept = this
                .update(cx, |this, cx| {
                    let keep_it = this.generation == generation;
                    if keep_it {
                        this.previews = Some(OpenPreviews {
                            window,
                            key,
                            keep,
                            away: None,
                            _watch: Self::watch_previews(cx),
                        });
                    }
                    keep_it
                })
                .unwrap_or(false);
            if !kept {
                cx.update(|cx| previews::close(window, cx));
            }
        })
        .detach();
    }

    /// Closes the previews when the pointer has been away from them for a while.
    fn watch_previews(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POINTER_POLL).await;
                let Ok(open) = this.update(cx, |this, cx| this.check_previews(cx)) else {
                    break;
                };
                if !open {
                    break;
                }
            }
        })
    }

    /// Whether the previews stay.
    fn check_previews(&mut self, cx: &mut Context<Self>) -> bool {
        let grace = cx.global::<ui::Theme>().preview_grace;
        let pointer = self.surface.and_then(|surface| surface.pointer());
        let Some(open) = &mut self.previews else {
            return false;
        };
        let (left, top, right, bottom) = open.keep;
        let inside = pointer.is_some_and(|(x, y)| x >= left && x < right && y >= top && y < bottom);
        if inside {
            open.away = None;
            return true;
        }
        let since = *open.away.get_or_insert_with(Instant::now);
        if since.elapsed() < grace {
            return true;
        }
        self.hide_tooltip(cx);
        false
    }

    /// Follows the windows of the program coming and going.
    fn refresh_previews(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.previews else {
            return;
        };
        let (window, key) = (open.window, open.key.clone());
        let index = self.entries.iter().position(|entry| entry.key == key);
        let cards = index
            .map(|index| self.cards_of(index, cx))
            .unwrap_or_default();
        let Some(index) = index.filter(|_| !cards.is_empty()) else {
            self.hide_tooltip(cx);
            return;
        };
        let current = window.read(cx).ok();
        if current.is_some_and(|view| view.cards() == &cards[..]) {
            return;
        }
        let surface = current.and_then(|view| view.surface());
        let (plan, bounds, keep) = self.previews_frame(Slot::App(index), cards.len(), cx);
        let icon = self.meta.get(&key).and_then(|meta| meta.icon.clone());
        let _ = window.update(cx, |view, _, cx| {
            view.set(Content { cards, icon }, plan, cx)
        });
        if let Some(surface) = surface {
            let (x, y) = (bounds.origin.x.into(), bounds.origin.y.into());
            let (width, height) = (bounds.size.width.into(), bounds.size.height.into());
            later(cx, move || surface.reframe(x, y, width, height));
        }
        if let Some(open) = &mut self.previews {
            open.keep = keep;
        }
    }

    /// Shows a window of the program, going to its desktop if need be.
    pub fn show_window(&mut self, id: WindowId, cx: &mut Context<Self>) {
        self.hide_tooltip(cx);
        match apps::go_to(&self.snapshot, id) {
            Click::Switch(desktop, window) => platform::desktops::activate(desktop, window),
            _ => focus_later(id, cx),
        }
    }

    /// Where the tooltip of an icon stands.
    fn anchor_of(&self, slot: Slot) -> tooltip::Anchor {
        let along = px(self.layout.center(self.rows.cell_of(slot)));
        let (origin, size) = (self.bounds.origin, self.bounds.size);
        match self.config.position {
            DockPosition::Bottom => tooltip::Anchor::Above {
                center_x: origin.x + along,
                top: origin.y,
            },
            DockPosition::Left => tooltip::Anchor::Right {
                left: origin.x + size.width,
                center_y: origin.y + along,
            },
            DockPosition::Right => tooltip::Anchor::Left {
                right: origin.x,
                center_y: origin.y + along,
            },
        }
    }

    /// Where a menu of an icon stands.
    fn menu_placement(&self, slot: Slot) -> Placement {
        let along = px(self.layout.center(self.rows.cell_of(slot)));
        let (origin, size) = (self.bounds.origin, self.bounds.size);
        match self.config.position {
            DockPosition::Bottom => Placement::Above {
                center_x: origin.x + along,
                bottom: origin.y,
            },
            DockPosition::Left => Placement::Right {
                left: origin.x + size.width,
                center_y: origin.y + along,
            },
            DockPosition::Right => Placement::Left {
                right: origin.x,
                center_y: origin.y + along,
            },
        }
    }

    /// Closes the tooltip and cancels any that is still pending.
    fn hide_tooltip(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.hovered = None;
        if let Some(open) = self.previews.take() {
            let window = open.window;
            cx.defer(move |cx| previews::close(window, cx));
        }
        if let Some(window) = self.tooltip.take() {
            cx.defer(move |cx| tooltip::close(window, cx));
        }
    }

    fn hide_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(window) = self.menu.take() {
            cx.defer(move |cx| crate::menu::close(window, cx));
        }
    }

    fn open_menu(&mut self, slot: Slot, cx: &mut Context<Self>) {
        if !self.exists(slot) {
            return;
        }
        self.hide_tooltip(cx);
        self.hide_menu(cx);
        let rows = match slot {
            Slot::Launcher => return,
            Slot::Bin => menu::bin_rows(self.bin_empty),
            Slot::App(index) if self.entries[index].kind == Kind::Separator => {
                menu::separator_rows(&self.entries[index].key)
            }
            Slot::App(index) if self.entries[index].kind == Kind::Folder => {
                match self.folder(&self.entries[index].key) {
                    Some(folder) => menu::folder_rows(folder.id),
                    None => return,
                }
            }
            Slot::App(index) => self.rows_of(&self.entries[index], false, cx),
        };
        let placement = self.menu_placement(slot);
        self.show_menu(rows, placement, cx);
    }

    /// The menu of a program.
    fn rows_of(
        &self,
        entry: &Entry,
        in_folder: bool,
        cx: &App,
    ) -> Vec<crate::menu::Row<menu::Action>> {
        let titles: Vec<_> = entry
            .windows
            .iter()
            .filter_map(|&id| self.snapshot.windows.iter().find(|w| w.id == id))
            .map(|window| (window.id, window.title.clone()))
            .collect();
        let moves = self.move_targets(entry, cx);
        menu::app_rows(entry, &titles, self.executable_of(entry), &moves, in_folder)
    }

    fn show_menu(
        &mut self,
        rows: Vec<crate::menu::Row<menu::Action>>,
        placement: Placement,
        cx: &mut Context<Self>,
    ) {
        // The pointer is on the dock, so this is the dock's monitor.
        let screen = screens::at_cursor(cx).unwrap_or_default();
        let dock = cx.weak_entity();
        cx.spawn(async move |this, cx| {
            let opening = cx.update(|cx| {
                let on_close = move |closed, cx: &mut App| {
                    if let Closed::Picked(action) = closed {
                        let _ = dock.update(cx, |dock, cx| dock.perform(action, cx));
                    }
                };
                crate::menu::open(rows, placement, screen, on_close, cx)
            });
            match opening.await {
                Ok(window) => {
                    let _ = this.update(cx, |this, _| this.menu = Some(window));
                }
                Err(error) => tracing::warn!(%error, "cannot open the menu"),
            }
        })
        .detach();
    }

    /// The other desktops the most recent window of a program can go to.
    fn move_targets(&self, entry: &Entry, cx: &App) -> Vec<menu::MoveTarget> {
        let desktops = &self.desktop.read(cx).desktops;
        let window = entry
            .windows
            .first()
            .and_then(|&id| self.snapshot.windows.iter().find(|w| w.id == id));
        match window {
            Some(window) => menu::move_targets(window, desktops),
            None => Vec::new(),
        }
    }

    /// The file to reveal for "show location"; store applications have none.
    fn executable_of(&self, entry: &Entry) -> Option<PathBuf> {
        if matches!(entry.target, AppTarget::Aumid { .. }) {
            return None;
        }
        let running = entry
            .windows
            .iter()
            .filter_map(|&id| self.snapshot.windows.iter().find(|w| w.id == id))
            .find_map(|window| window.app.exe.clone());
        running.or_else(|| {
            self.pins
                .iter()
                .flat_map(Pin::programs)
                .find(|app| apps::pin_key(&app.target) == entry.key)
                .and_then(|app| app.identity.exe.clone())
        })
    }

    /// The window of the dock, to keep it above the launcher and the overview.
    pub fn surface(&self) -> Option<SurfaceHandle> {
        self.surface
    }

    /// The launcher or the overview opened or closed: a hidden dock comes back
    /// with them.
    pub fn overlay_changed(&mut self, cx: &mut Context<Self>) {
        self.update_presence(cx);
    }

    /// The key of the pinned icon that stands for the program, if there is one.
    pub fn pinned_key(&self, target: &AppTarget, identity: &AppIdentity) -> Option<String> {
        self.pins
            .iter()
            .flat_map(Pin::programs)
            .find(|app| apps::same_program(app, target, identity))
            .map(|app| apps::pin_key(&app.target))
    }

    /// Pins a program that need not be running.
    pub fn pin_target(&mut self, target: AppTarget, identity: AppIdentity, cx: &mut Context<Self>) {
        if self.pinned_key(&target, &identity).is_some() {
            return;
        }
        self.pins.push(Pin::App(Pinned {
            target,
            identity,
            name: None,
        }));
        self.save_pinned(cx);
        self.refresh(cx);
    }

    fn perform(&mut self, action: menu::Action, cx: &mut Context<Self>) {
        use menu::Action;
        match action {
            Action::Focus(window) => match apps::go_to(&self.snapshot, window) {
                Click::Switch(desktop, window) => platform::desktops::activate(desktop, window),
                _ => focus_later(window, cx),
            },
            Action::Move(window, desktop) => platform::desktops::move_window(window, desktop),
            Action::ShowWindows(window) => self.show_windows(window, cx),
            Action::NewWindow(target) => launch(target, cx),
            Action::Close(windows) => {
                for window in windows {
                    platform::window_ops::close(window);
                }
            }
            Action::Pin(key) => self.pin(&key, self.pins.len(), cx),
            Action::Unpin(key) => self.unpin(&key, cx),
            Action::AddSeparator(key) => self.add_separator(&key, cx),
            Action::RemoveFromFolder(key) => self.remove_from_folder(&key, cx),
            Action::OpenFolder(id) => {
                let key = format!("folder:{id}");
                if let Some(index) = self.entries.iter().position(|entry| entry.key == key) {
                    self.open_folder(index, cx);
                }
            }
            Action::Dissolve(id) => self.dissolve(id, cx),
            Action::RemoveSeparator(key) => self.remove_pin(&key, cx),
            Action::ShowLocation(path) => in_background(cx, move || show_location(&path)),
            Action::OpenBin => open_bin(cx),
            Action::EmptyBin => in_background(cx, || {
                // Closing the confirmation also reports an error.
                if let Err(error) = platform::recycle_bin::empty() {
                    tracing::info!(%error, "the bin was not emptied");
                }
            }),
        }
    }

    /// All windows of the program that owns this one, side by side.
    fn show_windows(&mut self, window: WindowId, cx: &mut Context<Self>) {
        let desktop = self.desktop.clone();
        cx.spawn(async move |_, cx| {
            // Or the closing menu would take the focus from the overview.
            cx.background_executor().timer(MENU_CLOSE).await;
            cx.update(|cx| overview::show_program_of(&desktop, window, cx));
        })
        .detach();
    }

    /// Pins the running program `key` at `position` among the pinned ones.
    fn pin(&mut self, key: &str, position: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.iter().find(|e| e.key == key && !e.pinned) else {
            return;
        };
        let identity = entry
            .windows
            .first()
            .and_then(|&id| self.snapshot.windows.iter().find(|w| w.id == id))
            .map(|window| window.app.clone())
            .unwrap_or_default();
        let app = Pinned {
            target: entry.target.clone(),
            identity,
            name: None,
        };
        self.pins
            .insert(position.min(self.pins.len()), Pin::App(app));
        self.save_pinned(cx);
        self.refresh(cx);
    }

    pub fn unpin(&mut self, key: &str, cx: &mut Context<Self>) {
        self.pins.retain(|pin| pin.key() != key);
        for pin in &mut self.pins {
            if let Pin::Folder(folder) = pin {
                folder.apps.retain(|app| apps::pin_key(&app.target) != key);
            }
        }
        self.tidy_pins();
        self.save_pinned(cx);
        self.refresh(cx);
    }

    fn folder(&self, key: &str) -> Option<&apps::Folder> {
        self.pins.iter().find_map(|pin| match pin {
            Pin::Folder(folder) if pin.key() == key => Some(folder),
            _ => None,
        })
    }

    /// An empty folder goes, and one with a single program is that program.
    fn tidy_pins(&mut self) {
        let pins = std::mem::take(&mut self.pins);
        for pin in pins {
            match pin {
                Pin::Folder(folder) if folder.apps.is_empty() => {}
                Pin::Folder(mut folder) if folder.apps.len() == 1 => {
                    self.pins.push(Pin::App(folder.apps.remove(0)));
                }
                other => self.pins.push(other),
            }
        }
    }

    /// A program to put in a folder: a pinned one is taken out of the dock, a
    /// running one is made from its window.
    fn take_program(&mut self, key: &str) -> Option<Pinned> {
        let at = self
            .pins
            .iter()
            .position(|pin| matches!(pin, Pin::App(app) if apps::pin_key(&app.target) == key));
        if let Some(at) = at
            && let Pin::App(app) = self.pins.remove(at)
        {
            return Some(app);
        }
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.key == key && !entry.pinned && entry.kind == Kind::App)?;
        let identity = entry
            .windows
            .first()
            .and_then(|&id| self.snapshot.windows.iter().find(|w| w.id == id))
            .map(|window| window.app.clone())
            .unwrap_or_default();
        Some(Pinned {
            target: entry.target.clone(),
            identity,
            name: None,
        })
    }

    /// A folder of two programs, where `onto` stands.
    fn make_folder(&mut self, dragged: &str, onto: &str, cx: &mut Context<Self>) {
        if dragged == onto {
            return;
        }
        let Some(dragged) = self.take_program(dragged) else {
            return;
        };
        let at = self
            .pins
            .iter()
            .position(|pin| matches!(pin, Pin::App(app) if apps::pin_key(&app.target) == onto));
        let target = match at {
            Some(at) => match self.pins.remove(at) {
                Pin::App(app) => Some(app),
                _ => None,
            },
            None => self.take_program(onto),
        };
        let Some(target) = target else {
            // Nothing to join: the program stays where it is.
            self.pins.push(Pin::App(dragged));
            self.refresh(cx);
            return;
        };
        let id = self.next_id;
        self.next_id += 1;
        let folder = Pin::Folder(apps::Folder {
            id,
            name: strings::get().new_folder.to_owned(),
            apps: vec![target, dragged],
        });
        match at {
            Some(at) => self.pins.insert(at.min(self.pins.len()), folder),
            None => self.pins.push(folder),
        }
        self.save_pinned(cx);
        self.refresh(cx);
        let key = format!("folder:{id}");
        if let Some(index) = self.entries.iter().position(|entry| entry.key == key) {
            self.open_folder(index, cx);
        }
    }

    fn add_to_folder(&mut self, dragged: &str, folder_key: &str, cx: &mut Context<Self>) {
        let Some(program) = self.take_program(dragged) else {
            return;
        };
        let found = self.pins.iter_mut().find_map(|pin| match pin {
            Pin::Folder(folder) if format!("folder:{}", folder.id) == folder_key => Some(folder),
            _ => None,
        });
        match found {
            Some(folder) => folder.apps.push(program),
            None => self.pins.push(Pin::App(program)),
        }
        self.save_pinned(cx);
        self.refresh(cx);
    }

    /// Puts a program of a folder back in the dock, after the folder.
    fn remove_from_folder(&mut self, key: &str, cx: &mut Context<Self>) {
        let mut taken = None;
        let mut at = 0;
        for (index, pin) in self.pins.iter_mut().enumerate() {
            if let Pin::Folder(folder) = pin
                && let Some(place) = folder
                    .apps
                    .iter()
                    .position(|app| apps::pin_key(&app.target) == key)
            {
                taken = Some(folder.apps.remove(place));
                at = index;
                break;
            }
        }
        let Some(program) = taken else {
            return;
        };
        self.pins.insert(at + 1, Pin::App(program));
        self.tidy_pins();
        self.save_pinned(cx);
        self.refresh(cx);
    }

    /// The folder falls apart into its programs.
    fn dissolve(&mut self, id: u32, cx: &mut Context<Self>) {
        let pins = std::mem::take(&mut self.pins);
        for pin in pins {
            match pin {
                Pin::Folder(folder) if folder.id == id => {
                    self.pins.extend(folder.apps.into_iter().map(Pin::App));
                }
                other => self.pins.push(other),
            }
        }
        self.save_pinned(cx);
        self.refresh(cx);
    }

    /// Names a folder; an empty name changes nothing.
    pub fn rename_folder(&mut self, id: u32, name: String, cx: &mut Context<Self>) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        for pin in &mut self.pins {
            if let Pin::Folder(folder) = pin
                && folder.id == id
                && folder.name != name
            {
                folder.name = name.to_owned();
                self.save_pinned(cx);
                cx.notify();
                return;
            }
        }
    }

    /// A program of a folder moves to another place in it.
    pub fn reorder_folder(&mut self, id: u32, from: usize, to: usize, cx: &mut Context<Self>) {
        for pin in &mut self.pins {
            if let Pin::Folder(folder) = pin
                && folder.id == id
                && from < folder.apps.len()
                && to < folder.apps.len()
            {
                let app = folder.apps.remove(from);
                folder.apps.insert(to, app);
                self.save_pinned(cx);
                return;
            }
        }
    }

    /// The program of a folder as an icon would have it.
    fn member_entry(&self, key: &str) -> Option<Entry> {
        let app = self
            .pins
            .iter()
            .flat_map(Pin::programs)
            .find(|app| apps::pin_key(&app.target) == key)?;
        Some(Entry {
            key: key.to_owned(),
            target: app.target.clone(),
            pinned: true,
            windows: apps::windows_of(&self.snapshot, app),
            kind: Kind::App,
        })
    }

    /// Does what a click on the program of a folder does.
    pub fn open_member(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(entry) = self.member_entry(key) {
            self.run_entry(entry, false, cx);
        }
    }

    /// The menu of a program of a folder, at the pointer.
    pub fn open_member_menu(&mut self, key: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(entry) = self.member_entry(key) {
            let rows = self.rows_of(&entry, true, cx);
            self.show_menu(rows, Placement::At(at), cx);
        }
    }

    /// The picture that follows the pointer when an icon is dragged.
    fn drag_icon(&self, index: usize) -> Option<PathBuf> {
        let entry = &self.entries[index];
        let key = if entry.kind == Kind::Folder {
            self.folder(&entry.key)
                .and_then(|folder| folder.apps.first())
                .map(|app| apps::pin_key(&app.target))?
        } else {
            entry.key.clone()
        };
        self.meta.get(&key).and_then(|meta| meta.icon.clone())
    }

    /// Opens the folder above its icon.
    fn open_folder(&mut self, index: usize, cx: &mut Context<Self>) {
        self.hide_tooltip(cx);
        self.hide_menu(cx);
        let Some(folder) = self.folder(&self.entries[index].key) else {
            return;
        };
        let (id, name) = (folder.id, folder.name.clone());
        let members: Vec<Member> = folder
            .apps
            .iter()
            .map(|app| {
                let key = apps::pin_key(&app.target);
                let meta = self.meta.get(&key);
                Member {
                    name: app
                        .name
                        .clone()
                        .map(Into::into)
                        .or_else(|| meta.map(|meta| meta.name.clone()))
                        .unwrap_or_default(),
                    icon: meta.and_then(|meta| meta.icon.clone()),
                    running: !apps::windows_of(&self.snapshot, app).is_empty(),
                    key,
                }
            })
            .collect();
        let placement = self.menu_placement(Slot::App(index));
        let screen = screens::at_cursor(cx).unwrap_or_default();
        let dock = cx.weak_entity();
        cx.spawn(async move |this, cx| {
            let opening =
                cx.update(|cx| folder::open(id, name, members, placement, screen, dock, cx));
            match opening.await {
                Ok(window) => {
                    let _ = this.update(cx, |this, _| this.menu = Some(window));
                }
                Err(error) => tracing::warn!(%error, "cannot open the folder"),
            }
        })
        .detach();
    }

    /// The square an icon of a folder is: its first programs, small.
    fn folder_tile(&self, key: &str, scale: f32, theme: &ui::Theme) -> AnyElement {
        let size = px(self.config.icon_size * scale);
        let gap = size * 0.08;
        let mini = (size - gap * 3.) / 2.;
        let icons = self.folder(key).into_iter().flat_map(|folder| {
            folder
                .apps
                .iter()
                .take(4)
                .map(|app| self.meta.get(&apps::pin_key(&app.target)))
        });
        div()
            .size(size)
            .p(gap)
            .flex()
            .flex_wrap()
            .gap(gap)
            .rounded(theme.radius_button)
            .bg(theme.placeholder_bg)
            .children(icons.map(|meta| {
                let tile = div().size(mini).flex_none();
                match meta.and_then(|meta| meta.icon.clone()) {
                    Some(path) => tile.child(img(path).size(mini)),
                    None => tile,
                }
            }))
            .into_any_element()
    }

    /// Takes a pin away: a separator, or whatever the key names.
    fn remove_pin(&mut self, key: &str, cx: &mut Context<Self>) {
        self.pins.retain(|pin| pin.key() != key);
        self.save_pinned(cx);
        self.refresh(cx);
    }

    /// A line of the user's right after the pinned thing with this key.
    fn add_separator(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(at) = self.pins.iter().position(|pin| pin.key() == key) else {
            return;
        };
        let id = self.next_id;
        self.next_id += 1;
        self.pins.insert(at + 1, Pin::Separator(id));
        self.save_pinned(cx);
        self.refresh(cx);
    }

    fn save_pinned(&self, cx: &App) {
        let path = self.config_path.clone();
        let pinned = apps::items_of(&self.pins);
        in_background(cx, move || {
            if let Err(error) = config::update_pinned(&path, pinned) {
                tracing::warn!(%error, "cannot save the pinned programs");
            }
        });
    }

    fn start_drag(&mut self, key: String, cx: &mut Context<Self>) {
        self.hide_tooltip(cx);
        self.hide_menu(cx);
        self.drag = Some(Drag {
            key,
            position: Point::default(),
            reordered: false,
            hold: None,
        });
        cx.notify();
    }

    /// Dragged this far above the dock, a pinned icon gets unpinned.
    fn leaves_the_dock(&self, position: Point<Pixels>) -> bool {
        let slot = px(self.layout.slot);
        match self.config.position {
            DockPosition::Bottom => position.y < -slot,
            DockPosition::Left => position.x > self.bounds.size.width + slot,
            DockPosition::Right => position.x < -slot,
        }
    }

    /// The cell under the pointer; the position is relative to the dock window.
    fn slot_at(&self, position: Point<Pixels>) -> Option<Slot> {
        let along = if self.layout.horizontal() {
            position.x
        } else {
            position.y
        };
        self.rows.slot_at(self.layout.at(along.into()))
    }

    /// How far along its icon the pointer is, as a share of the icon's length,
    /// and which pinned thing it is over (the nearest one, off the pinned ones).
    fn over_pin(&self, position: Point<Pixels>) -> (usize, f32) {
        let along = f32::from(if self.layout.horizontal() {
            position.x
        } else {
            position.y
        });
        let last = self.pins.len().saturating_sub(1);
        let cell = self.layout.at(along);
        let (start, length) = self.layout.span(cell);
        let fraction = ((along - start) / length).clamp(0.0, 1.0);
        match self.rows.slot_at(cell) {
            Some(Slot::Launcher) => (0, 0.5),
            Some(Slot::App(index)) if index <= last => (index, fraction),
            // The running programs, the line before them, the bin.
            _ => (last, 1.0),
        }
    }

    /// Whether the dragged icon may rest on the pinned thing `over` to make or
    /// fill a folder.
    fn can_hold(&self, dragged: &str, over: usize) -> bool {
        let kind = |key: &str| {
            self.entries
                .iter()
                .find(|entry| entry.key == key)
                .map(|entry| entry.kind)
        };
        let Some(target) = self.entries.get(over) else {
            return false;
        };
        target.key != dragged
            && kind(dragged) == Some(Kind::App)
            && matches!(target.kind, Kind::App | Kind::Folder)
    }

    /// The icon being dragged rests on the thing with `key`, or on nothing.
    fn set_hold(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        let wait = cx.global::<ui::Theme>().folder_hold;
        let Some(drag) = &mut self.drag else {
            return;
        };
        let Some(key) = key else {
            if drag.hold.take().is_some() {
                cx.notify();
            }
            return;
        };
        if drag.hold.as_ref().is_some_and(|hold| hold.key == key) {
            return;
        }
        let since = Instant::now();
        drag.hold = Some(Hold {
            key: key.clone(),
            since,
            ready: false,
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(hold) = this.drag.as_mut().and_then(|drag| drag.hold.as_mut())
                    && hold.key == key
                    && hold.since == since
                {
                    hold.ready = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let removing = self.leaves_the_dock(position);
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.position = position;
        let key = drag.key.clone();
        cx.notify();
        if removing || self.pins.is_empty() {
            self.set_hold(None, cx);
            return;
        }

        let (over, fraction) = self.over_pin(position);
        let can_hold = self.can_hold(&key, over);
        let from = self.pins.iter().position(|pin| pin.key() == key);
        let verdict = match from {
            // Pinned icons move out of the way as the pointer passes them.
            Some(from) => folder::judge(from, over, fraction, can_hold),
            // A running program only rests on what it could join.
            None if can_hold && (0.35..=0.65).contains(&fraction) => Verdict::Hold(over),
            None => Verdict::Stay,
        };
        match verdict {
            Verdict::Hold(over) => {
                let hold = self.entries.get(over).map(|entry| entry.key.clone());
                self.set_hold(hold, cx);
            }
            Verdict::Stay => self.set_hold(None, cx),
            Verdict::Move(to) => {
                self.set_hold(None, cx);
                if let Some(from) = from {
                    let pin = self.pins.remove(from);
                    self.pins.insert(to.min(self.pins.len()), pin);
                    if let Some(drag) = &mut self.drag {
                        drag.reordered = true;
                    }
                    self.refresh(cx);
                }
            }
        }
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        cx.notify();
        let removing = self.leaves_the_dock(drag.position);
        if !removing && let Some(hold) = drag.hold.filter(|hold| hold.ready) {
            let kind = self
                .entries
                .iter()
                .find(|entry| entry.key == hold.key)
                .map(|entry| entry.kind);
            match kind {
                Some(Kind::App) => self.make_folder(&drag.key, &hold.key, cx),
                Some(Kind::Folder) => self.add_to_folder(&drag.key, &hold.key, cx),
                _ => {}
            }
            return;
        }
        let pin = self.pins.iter().find(|pin| pin.key() == drag.key);
        if let Some(pin) = pin {
            if removing && !matches!(pin, Pin::Folder(_)) {
                self.remove_pin(&drag.key, cx);
            } else if drag.reordered {
                self.save_pinned(cx);
            }
        } else if !removing {
            // A running program dropped among the pinned ones joins them.
            let index = match self.slot_at(drag.position) {
                Some(Slot::Launcher) => Some(0),
                Some(Slot::App(index)) if index <= self.pins.len() => Some(index),
                _ => None,
            };
            if let Some(index) = index {
                self.pin(&drag.key, index, cx);
            }
        }
    }

    fn activate(&mut self, slot: Slot, new_instance: bool, cx: &mut Context<Self>) {
        if !self.exists(slot) {
            return;
        }
        self.hide_tooltip(cx);
        self.hide_menu(cx);
        if !matches!(slot, Slot::Launcher) {
            cx.defer(|cx| launcher::hide(false, cx));
        }
        match slot {
            Slot::Launcher => cx.defer(launcher::toggle),
            Slot::App(index) if self.entries[index].kind == Kind::Folder => {
                self.open_folder(index, cx);
            }
            Slot::App(index) if self.entries[index].kind == Kind::Separator => {}
            Slot::App(index) => {
                let entry = self.entries[index].clone();
                self.run_entry(entry, new_instance, cx);
            }
            Slot::Bin => open_bin(cx),
        }
    }

    /// Starts, shows or hides a program as a click on its icon would.
    fn run_entry(&mut self, entry: Entry, new_instance: bool, cx: &mut Context<Self>) {
        if new_instance {
            launch(entry.target.clone(), cx);
            return;
        }
        let settings = &cx.global::<crate::surfaces::Resources>().config.dock;
        let behavior = apps::Behavior {
            single: settings.click_active,
            several: settings.click_many,
        };
        match apps::click(&entry, &self.snapshot, behavior) {
            Click::Nothing => {}
            Click::Windows(window) => self.show_windows(window, cx),
            Click::Focus(window) => focus_later(window, cx),
            Click::Switch(desktop, window) => platform::desktops::activate(desktop, window),
            Click::Minimize(window) => platform::window_ops::minimize(window),
            Click::Launch => {
                launch(entry.target.clone(), cx);
                self.bounce_until_started(entry.key, cx);
            }
        }
    }

    fn bounce_until_started(&mut self, key: String, cx: &mut Context<Self>) {
        self.launching.insert(key.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LAUNCH_TIMEOUT).await;
            let _ = this.update(cx, |this, cx| {
                if this.launching.remove(&key) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn slot(&self, slot: Slot, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<ui::Theme>();
        let scale = self.scale_of(slot);
        let icon_size = px(self.config.icon_size * scale);
        let picture = |path: Option<&PathBuf>| match path {
            Some(path) => img(path.clone()).size(icon_size).into_any_element(),
            None => div()
                .size(icon_size)
                .rounded(theme.radius_button)
                .bg(theme.placeholder_bg)
                .into_any_element(),
        };

        let mut state = State::Idle;
        let mut launching = false;
        let (id, content): (SharedString, AnyElement) = match slot {
            Slot::Launcher => (
                "launcher".into(),
                ui::launcher_glyph(theme, icon_size * 0.8).into_any_element(),
            ),
            Slot::App(index) => {
                let entry = &self.entries[index];
                state = apps::state(entry, &self.snapshot);
                launching = self.launching.contains(&entry.key);
                let icon = self
                    .meta
                    .get(&entry.key)
                    .and_then(|meta| meta.icon.as_ref());
                let content = if entry.kind == Kind::Folder {
                    self.folder_tile(&entry.key, scale, theme)
                } else {
                    picture(icon)
                };
                (entry.key.clone().into(), content)
            }
            Slot::Bin => ("bin".into(), picture(self.bin_icon.as_ref())),
        };

        // Bounces while starting; hops once when asking for attention.
        let position = self.config.position;
        let bounce = (launching || state == State::Attention).then(|| {
            let height = f32::from(theme.bounce_height);
            let animation = Animation::new(theme.bounce_duration);
            let animation = if launching {
                animation.repeat()
            } else {
                animation
            };
            let kind = if launching { "launch" } else { "attention" };
            (
                SharedString::from(format!("{kind}-{id}")),
                animation,
                height,
            )
        });
        let content = match bounce {
            Some((id, animation, height)) => div()
                .relative()
                .child(content)
                .with_animation(id, animation, move |icon, progress| {
                    let lift = px((progress * PI).sin() * height);
                    match position {
                        DockPosition::Bottom => icon.top(-lift),
                        DockPosition::Left => icon.left(lift),
                        DockPosition::Right => icon.left(-lift),
                    }
                })
                .into_any_element(),
            None => content,
        };

        let indicator = match state {
            State::Idle => None,
            State::Running => Some((theme.indicator_running_width, theme.indicator_running)),
            State::Active => Some((theme.indicator_active_width, theme.accent)),
            State::Attention => Some((theme.indicator_active_width, theme.attention)),
        }
        .map(|(width, color)| {
            let thin = theme.indicator_height;
            let bar = div().absolute().rounded(thin / 2.).bg(color);
            let beside = (px(self.layout.slot * scale) - width) / 2.;
            // The bar lies along the edge of the screen the dock stands at.
            match position {
                DockPosition::Bottom => bar
                    .bottom(theme.indicator_offset)
                    .left(beside)
                    .w(width)
                    .h(thin),
                DockPosition::Left => bar
                    .left(theme.indicator_offset)
                    .top(beside)
                    .w(thin)
                    .h(width),
                DockPosition::Right => bar
                    .right(theme.indicator_offset)
                    .top(beside)
                    .w(thin)
                    .h(width),
            }
        });

        let (hover_bg, pressed_bg) = (theme.hover_bg, theme.pressed_bg);
        let magnifying = self.config.magnification;
        // The dragged icon fades when letting go would unpin it.
        let removing = self.drag.as_ref().is_some_and(|drag| {
            drag.key.as_str() == id.as_ref() && self.leaves_the_dock(drag.position)
        });
        let opacity = if removing {
            theme.removing_opacity
        } else {
            1.0
        };
        let held = self
            .drag
            .as_ref()
            .and_then(|drag| drag.hold.as_ref())
            .is_some_and(|hold| hold.ready && hold.key.as_str() == id.as_ref());
        let outline = if held {
            theme.accent
        } else {
            gpui::transparent_black()
        };
        let dragged = match slot {
            Slot::App(index) => Some(DraggedApp {
                key: self.entries[index].key.clone(),
                icon: self.drag_icon(index),
                icon_size: self.config.icon_size,
                slot: self.layout.slot,
            }),
            _ => None,
        };
        let view = cx.weak_entity();

        let element = div()
            .id(id)
            .opacity(opacity)
            .relative()
            .size(px(self.layout.slot * scale))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_button)
            .border_2()
            .border_color(outline)
            // A highlight would grow with the icon out of the panel.
            .when_active(state == State::Active && !magnifying, hover_bg)
            .hover(move |style| {
                if magnifying {
                    style
                } else {
                    style.bg(hover_bg)
                }
            })
            .active(move |style| {
                if magnifying {
                    style
                } else {
                    style.bg(pressed_bg)
                }
            })
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.hover(slot, *hovered, cx);
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.activate(slot, event.modifiers().shift, cx);
            }))
            .on_aux_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.is_middle_click() {
                    this.activate(slot, true, cx);
                } else if event.is_right_click() {
                    this.open_menu(slot, cx);
                }
            }))
            .child(content)
            .children(indicator);

        match dragged {
            Some(dragged) => element
                .on_drag(dragged, move |dragged, _, _, cx| {
                    let _ = view.update(cx, |view, cx| view.start_drag(dragged.key.clone(), cx));
                    cx.new(|_| DragPreview {
                        icon: dragged.icon.clone(),
                        icon_size: dragged.icon_size,
                        slot: dragged.slot,
                    })
                })
                .into_any_element(),
            None => element.into_any_element(),
        }
    }
}

/// The permanent highlight of the active program's slot.
trait ActiveHighlight: Styled + Sized {
    fn when_active(self, active: bool, color: gpui::Hsla) -> Self {
        if active { self.bg(color) } else { self }
    }
}

impl<T: Styled> ActiveHighlight for T {}

/// Runs on the UI thread once the current update is over: activating another
/// window sends messages straight back into the shell's own windows.
fn focus_later(window: WindowId, cx: &App) {
    later(cx, move || platform::window_ops::focus(window));
}

fn later(cx: &App, work: impl FnOnce() + 'static) {
    cx.foreground_executor()
        .spawn(async move { work() })
        .detach();
}

fn in_background(cx: &App, work: impl FnOnce() + Send + 'static) {
    cx.background_executor()
        .spawn(async move { work() })
        .detach();
}

fn open_bin(cx: &App) {
    in_background(cx, || {
        if let Err(error) = platform::recycle_bin::open() {
            tracing::warn!(%error, "cannot open the bin");
        }
    });
}

fn show_location(path: &Path) {
    if let Err(error) = platform::window_ops::show_in_folder(path) {
        tracing::warn!(%error, path = %path.display(), "cannot show the file");
    }
}

fn launch(target: AppTarget, cx: &App) {
    cx.background_executor()
        .spawn(async move {
            if let Err(error) = platform::launch::launch(&target) {
                tracing::warn!(%error, ?target, "launch failed");
            }
        })
        .detach();
}

impl DockView {
    /// A line between groups; one of the user's has `index` of its entry.
    fn line(&self, index: Option<usize>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<ui::Theme>();
        let long = px(self.layout.slot * 0.6);
        let slot = px(self.layout.slot);
        let cell = div().flex_none().flex().items_center().justify_center();
        let cell = if self.layout.horizontal() {
            cell.w(px(SEPARATOR))
                .h(slot)
                .child(ui::separator(theme, long))
        } else {
            cell.h(px(SEPARATOR))
                .w(slot)
                .child(ui::separator_flat(theme, long))
        };
        let Some(index) = index else {
            return cell.into_any_element();
        };
        let key = self.entries[index].key.clone();
        let (icon_size, slot) = (self.config.icon_size, self.layout.slot);
        let view = cx.weak_entity();
        let dragged = DraggedApp {
            key: key.clone(),
            icon: None,
            icon_size,
            slot,
        };
        cell.id(SharedString::from(key))
            .on_aux_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.is_right_click() {
                    this.open_menu(Slot::App(index), cx);
                }
            }))
            .on_drag(dragged, move |dragged, _, _, cx| {
                let _ = view.update(cx, |view, cx| view.start_drag(dragged.key.clone(), cx));
                cx.new(|_| DragPreview {
                    icon: None,
                    icon_size,
                    slot,
                })
            })
            .into_any_element()
    }
}

impl Render for DockView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let mut slots = vec![self.slot(Slot::Launcher, cx)];
        for item in self.glide.order(self.entries.len()) {
            match item {
                Item::Real(index) => {
                    if self.rows.auto_before == Some(index) {
                        slots.push(self.line(None, cx));
                    }
                    if self.entries[index].kind == Kind::Separator {
                        slots.push(self.line(Some(index), cx));
                        continue;
                    }
                    let fraction = self.slot_fraction(&self.entries[index].key, cx);
                    let slot = self.slot(Slot::App(index), cx);
                    slots.push(if fraction < 1.0 {
                        self.narrowed(slot, fraction)
                    } else {
                        slot
                    });
                }
                Item::Gone(gone) => slots.push(self.ghost(&self.glide.going()[gone], cx)),
            }
        }
        if self.config.show_bin {
            slots.push(self.line(None, cx));
            slots.push(self.slot(Slot::Bin, cx));
        }
        let theme = cx.global::<ui::Theme>();

        let magnifying = self.config.magnification;
        let position = self.config.position;
        let thickness = px(self.layout.thickness());
        let inset = px(PADDING - 1.);
        let panel = div().flex();
        let panel = if self.layout.horizontal() {
            // The border takes one pixel of the padding.
            panel.px(inset)
        } else {
            panel.flex_col().py(inset)
        };
        // Growing icons reach out of the panel, away from its edge.
        let panel = match (magnifying, position) {
            (false, _) => panel.size_full().items_center(),
            (true, DockPosition::Bottom) => panel.w_full().h(thickness).items_end().pb(inset),
            (true, DockPosition::Left) => panel.h_full().w(thickness).items_start().pl(inset),
            (true, DockPosition::Right) => panel.h_full().w(thickness).items_end().pr(inset),
        };
        let panel = panel
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_panel)
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<DraggedApp>, _, cx| {
                    this.drag_to(event.event.position, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_drag(cx)),
            )
            .children(slots);
        if !magnifying {
            return panel.into_any_element();
        }
        let root = div().size_full().flex();
        match position {
            DockPosition::Bottom => root.flex_col().justify_end().child(panel),
            DockPosition::Left => root.child(panel),
            DockPosition::Right => root.justify_end().child(panel),
        }
        .into_any_element()
    }
}
