use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use config::AppTarget;
use gpui::{
    AnyElement, App, BorrowAppContext as _, BoxShadow, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Subscription, Window, div,
    ease_out_quint, img, point, px,
};
use platform::desktops::{self, DesktopId};
use platform::thumbnails::Thumbnail;
use platform::window_ops::{self, Frame};
use platform::window_style::SurfaceHandle;
use platform::windows_tracker::{WindowId, WindowInfo};

use super::layout::{self, Direction};
use crate::desktop::{Desktop, on_desktop, refocus_target};
use crate::frames::Frames;
use crate::programs::running_app;
use crate::shell::{self, Shell};
use crate::strings;
use crate::switcher::{resist, target};

/// How much longer than its animation a closing overview may stay, should
/// frames be late.
const CLOSE_GRACE: Duration = Duration::from_millis(60);
/// The order a dropped desktop was given is shown until Windows reports it, but
/// not for longer than this.
const HINT: Duration = Duration::from_secs(1);
/// The overview shows the desktop on screen after this, if Windows never says
/// it has switched.
const WAIT: Duration = Duration::from_secs(1);
/// Time for Explorer to hand the focus to the new desktop before the overview
/// takes it back.
const REFOCUS: Duration = Duration::from_millis(150);
/// Losing the focus does not close the overview for this long after a switch.
const CALM: Duration = Duration::from_millis(500);

/// Which windows are laid out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// Those of one desktop, under the strip of desktops.
    All,
    /// Those of one program, by its key, from every desktop.
    Program(String),
}

/// One window in the grid.
struct Item {
    window: WindowId,
    desktop: Option<DesktopId>,
    on_current_desktop: bool,
    target: Option<AppTarget>,
    title: SharedString,
    /// Without it only the icon is shown.
    thumbnail: Option<Thumbnail>,
    /// Where the window really is.
    source: Frame,
    /// Where it sits in the overview.
    slot: Frame,
}

/// The grid of a desktop that is not the one shown, on its way in or out.
struct Lane {
    /// The desktop's place in the list.
    index: usize,
    items: Vec<Item>,
}

/// One desktop in the strip.
struct Card {
    desktop: DesktopId,
    label: SharedString,
    wallpaper: Option<PathBuf>,
    /// Where it belongs in the strip.
    frame: Frame,
    /// While it makes room for another card: where it came from, and since when.
    glide: Option<(f32, Instant)>,
    /// Its windows, at their places on a miniature of the screen, counted from
    /// the card's corner.
    windows: Vec<(WindowId, Thumbnail, Frame)>,
}

/// How a card of the strip is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Plain,
    /// The desktop the grid shows, or the one a window is over.
    Marked,
    /// Lifted by the pointer.
    Carried,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grabbed {
    Window(WindowId),
    Card(DesktopId),
    Background,
}

/// The left button is held.
struct Press {
    grabbed: Grabbed,
    from: (f32, f32),
    at: (f32, f32),
    /// Where in the grabbed card the pointer is.
    grab: (f32, f32),
    dragging: bool,
}

enum Phase {
    Hidden,
    /// Flying to the grid, from this far along.
    Opening(Instant, f32),
    Open,
    /// Where the fingers have brought it.
    Following(f32),
    /// Flying back; the window that gets the focus afterwards, and how far
    /// along it started.
    Closing(Instant, Option<WindowId>, f32),
}

impl Phase {
    /// The overview is up and not on its way out.
    fn shown(&self) -> bool {
        matches!(self, Phase::Opening(..) | Phase::Open | Phase::Following(_))
    }
}

/// The grids of the desktops sliding past under the strip.
#[derive(Debug, Clone, Copy)]
enum Turn {
    /// Fingers hold it; `base` is the desktop the swipe began on and `origin`
    /// how far from it the grids already were.
    Following { base: usize, origin: f32 },
    Settling {
        start: Instant,
        from: f32,
        to: usize,
    },
    /// Waiting for Windows to show the desktop.
    Waiting { to: usize, since: Instant },
}

pub struct OverviewView {
    desktop: Entity<Desktop>,
    surface: Option<SurfaceHandle>,
    /// Size of the screen in logical pixels.
    screen: (f32, f32),
    mode: Mode,
    phase: Phase,
    /// The desktop whose windows the grid shows.
    shown: Option<DesktopId>,
    /// Its place in the list.
    shown_at: usize,
    /// Where the grids are, counted in desktops from the first; `shown_at`
    /// unless they slide.
    position: f32,
    turn: Option<Turn>,
    /// Losing the focus closes the overview, but not before this.
    calm_until: Instant,
    items: Vec<Item>,
    /// The other desktops' grids, while they slide.
    others: Vec<Lane>,
    cards: Vec<Card>,
    /// The places of the strip, in the order the cards are shown in.
    slots: Vec<Frame>,
    /// The "new desktop" card, while the strip is shown.
    add: Option<Frame>,
    /// The place the carried card would take.
    drag_to: Option<usize>,
    /// The order a desktop was dropped into, until Windows reports it.
    hint: Option<(Vec<DesktopId>, Instant)>,
    selected: Option<WindowId>,
    press: Option<Press>,
    /// The window to give the focus back to.
    previous: Option<WindowId>,
    was_active: bool,
    /// The gesture in progress takes the overview away rather than bringing it.
    gesture_closes: bool,
    icons: HashMap<AppTarget, PathBuf>,
    names: HashMap<AppTarget, SharedString>,
    /// Small copies of the wallpapers, by their files.
    wallpapers: HashMap<PathBuf, PathBuf>,
    requested_apps: HashSet<AppTarget>,
    requested_wallpapers: HashSet<PathBuf>,
    focus: FocusHandle,
    frames: Frames,
    _subscriptions: [Subscription; 2],
}

fn progress(start: Instant, duration: Duration) -> f32 {
    (start.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.0)
}

/// Where a card is now, on its way to its place.
fn card_x(card: &Card, duration: Duration) -> f32 {
    match card.glide {
        Some((from, start)) => {
            from + (card.frame.x - from) * ease_out_quint()(progress(start, duration))
        }
        None => card.frame.x,
    }
}

fn gliding(card: &Card, duration: Duration) -> bool {
    card.glide
        .is_some_and(|(_, start)| start.elapsed() < duration)
}

fn same_set(a: &[DesktopId], b: &[DesktopId]) -> bool {
    a.len() == b.len() && a.iter().all(|id| b.contains(id))
}

/// A window's place in logical pixels of the monitor whose top left corner is
/// `origin`.
fn source_frame(window: WindowId, scale: f32, origin: (f32, f32)) -> Option<Frame> {
    window_ops::frame(window).map(|frame| Frame {
        x: (frame.x - origin.0) / scale,
        y: (frame.y - origin.1) / scale,
        width: frame.width / scale,
        height: frame.height / scale,
    })
}

/// The top left corner of the overview's monitor in physical pixels.
fn monitor_origin(surface: SurfaceHandle) -> (f32, f32) {
    surface.monitor().map_or((0.0, 0.0), |monitor| {
        (monitor.left as f32, monitor.top as f32)
    })
}

fn at(position: Point<Pixels>) -> (f32, f32) {
    (position.x.into(), position.y.into())
}

impl OverviewView {
    pub fn new(
        desktop: Entity<Desktop>,
        surface: Option<SurfaceHandle>,
        screen: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let followed = cx.observe(&desktop, |this, _, cx| {
            if !this.phase.shown() {
                return;
            }
            match this.turn {
                None => this.rebuild(cx),
                Some(Turn::Waiting { to, .. }) => {
                    if this.desktops(cx).current == to {
                        this.arrived(cx);
                    }
                }
                Some(_) => {}
            }
        });
        // Losing the focus closes the overview.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.was_active = true;
            } else if this.was_active
                && this.phase.shown()
                && this.turn.is_none()
                && Instant::now() >= this.calm_until
            {
                this.hide_now(None, cx);
            }
        });
        Self {
            desktop,
            surface,
            screen,
            mode: Mode::All,
            phase: Phase::Hidden,
            shown: None,
            shown_at: 0,
            position: 0.0,
            turn: None,
            calm_until: Instant::now(),
            items: Vec::new(),
            others: Vec::new(),
            cards: Vec::new(),
            slots: Vec::new(),
            add: None,
            drag_to: None,
            hint: None,
            selected: None,
            press: None,
            previous: None,
            was_active: false,
            gesture_closes: false,
            icons: HashMap::new(),
            names: HashMap::new(),
            wallpapers: HashMap::new(),
            requested_apps: HashSet::new(),
            requested_wallpapers: HashSet::new(),
            focus: cx.focus_handle(),
            frames: Frames::default(),
            _subscriptions: [followed, activation],
        }
    }

    pub fn show(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.present(mode, Phase::Opening(Instant::now(), 0.0), window, cx);
    }

    fn desktops(&self, cx: &App) -> desktops::State {
        self.desktop.read(cx).desktops.clone()
    }

    fn present(&mut self, mode: Mode, phase: Phase, window: &mut Window, cx: &mut Context<Self>) {
        let Some(surface) = self.surface else {
            return;
        };
        // The window may have moved to a monitor of another size.
        let viewport = window.viewport_size();
        self.screen = (viewport.width.into(), viewport.height.into());
        self.mode = mode;
        self.phase = phase;
        self.selected = None;
        self.press = None;
        self.was_active = false;
        self.shown = None;
        self.turn = None;
        self.drag_to = None;
        self.hint = None;
        self.others.clear();
        self.previous = self.desktop.read(cx).snapshot.foreground;
        self.items.clear();
        self.cards.clear();
        self.rebuild(cx);
        window.focus(&self.focus, cx);
        announce(true, cx);
        cx.spawn(async move |this, cx| {
            surface.show_focused();
            // The animation starts when the window is on screen.
            let _ = this.update(cx, |this, cx| {
                if let Phase::Opening(_, from) = this.phase {
                    this.phase = Phase::Opening(Instant::now(), from);
                    cx.notify();
                }
            });
            let dock = cx.update(|cx| {
                shell::dock(cx).and_then(|dock| dock.read_with(cx, |dock, _| dock.surface()).ok())
            });
            if let Some(Some(dock)) = dock {
                dock.raise();
            }
        })
        .detach();
        cx.notify();
    }

    /// The fingers started bringing the overview up (`opens`) or taking an open
    /// one away. `mode` is what to open when nothing is. False when the
    /// movement has nothing to do here.
    pub fn gesture_begin(
        &mut self,
        up: bool,
        mode: Option<Mode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The desktops are sliding: let them arrive first.
        if self.turn.is_some() {
            return false;
        }
        if self.phase.shown() {
            // Back the way it came: down leaves the desktop's overview, up the
            // program's.
            let leaves = match self.mode {
                Mode::All => !up,
                Mode::Program(_) => up,
            };
            if !leaves {
                return false;
            }
            self.gesture_closes = true;
            self.press = None;
            self.phase = Phase::Following(1.0);
            cx.notify();
            return true;
        }
        let Some(mode) = mode.filter(|_| matches!(self.phase, Phase::Hidden)) else {
            return false;
        };
        self.gesture_closes = false;
        self.present(mode, Phase::Following(0.0), window, cx);
        true
    }

    /// `progress` of the gesture, 1 being all the way.
    pub fn gesture_update(&mut self, progress: f32, cx: &mut Context<Self>) {
        if !matches!(self.phase, Phase::Following(_)) {
            return;
        }
        let progress = progress.clamp(0.0, 1.0);
        self.phase = Phase::Following(if self.gesture_closes {
            1.0 - progress
        } else {
            progress
        });
        cx.notify();
    }

    /// The fingers left the pad; `commit` carries the gesture through.
    pub fn gesture_end(&mut self, commit: bool, cx: &mut Context<Self>) {
        let Phase::Following(at) = self.phase else {
            return;
        };
        if commit == self.gesture_closes {
            self.close(refocus_target(self.previous, cx), cx);
        } else {
            self.phase = Phase::Opening(Instant::now(), at);
            cx.notify();
        }
    }

    /// Flies back and gives the focus to where it was.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.close(refocus_target(self.previous, cx), cx);
    }

    /// Flies back and focuses `window`.
    fn close(&mut self, window: Option<WindowId>, cx: &mut Context<Self>) {
        self.finish_turn(cx);
        let from = match self.phase {
            Phase::Following(at) => at,
            Phase::Opening(..) | Phase::Open => 1.0,
            Phase::Hidden | Phase::Closing(..) => return,
        };
        let chosen = self
            .items
            .iter_mut()
            .find(|item| Some(item.window) == window);
        if let Some(item) = chosen {
            if let (false, Some(desktop)) = (item.on_current_desktop, item.desktop) {
                let window = item.window;
                self.hide_now(None, cx);
                desktops::activate(desktop, window);
                return;
            }
            // Registered again, it flies back above the others.
            if let Some(surface) = self.surface {
                item.thumbnail = Thumbnail::register(surface, item.window).ok();
            }
        }
        self.press = None;
        self.drag_to = None;
        let start = Instant::now();
        self.phase = Phase::Closing(start, window, from);
        // The animation ends itself in `render`; this is in case no frame comes.
        let patience = cx.global::<ui::Theme>().overview_duration + CLOSE_GRACE;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(patience).await;
            let _ = this.update(cx, |this, cx| {
                if matches!(this.phase, Phase::Closing(started, ..) if started == start) {
                    this.hide_now(window, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Takes the overview off the screen at once.
    pub fn hide_now(&mut self, focus: Option<WindowId>, cx: &mut Context<Self>) {
        if matches!(self.phase, Phase::Hidden) {
            return;
        }
        self.phase = Phase::Hidden;
        self.frames.finished("overview");
        self.press = None;
        self.turn = None;
        self.drag_to = None;
        self.hint = None;
        announce(false, cx);
        // Kept until the window is gone, so that it does not show empty.
        let items = std::mem::take(&mut self.items);
        let others = std::mem::take(&mut self.others);
        let cards = std::mem::take(&mut self.cards);
        self.add = None;
        let surface = self.surface;
        // Window messages must not be sent from inside an update.
        cx.foreground_executor()
            .spawn(async move {
                if let Some(focus) = focus {
                    window_ops::focus(focus);
                }
                if let Some(surface) = surface {
                    surface.set_visible(false);
                }
                drop((items, others, cards));
            })
            .detach();
        cx.notify();
    }

    /// The part of the screen the grid may use.
    fn grid_area(&self, theme: &ui::Theme) -> Frame {
        let margin = f32::from(theme.overview_margin);
        let top = f32::from(match self.mode {
            Mode::All => theme.overview_strip_height,
            Mode::Program(_) => theme.overview_heading_height,
        });
        let bottom = f32::from(theme.launcher_dock_space);
        Frame {
            x: margin,
            y: top,
            width: self.screen.0 - margin * 2.0,
            height: self.screen.1 - top - bottom,
        }
    }

    /// Where the desktop shown is in the list.
    fn shown_index(&self, state: &desktops::State) -> Option<usize> {
        let id = self.shown?;
        state.desktops.iter().position(|desktop| desktop.id == id)
    }

    /// The grid shows the desktop on screen until it is told otherwise, and
    /// whenever the one it showed is gone.
    fn sync_shown(&mut self, state: &desktops::State) {
        if self.shown_index(state).is_none() {
            self.shown = state.desktops.get(state.current).map(|desktop| desktop.id);
        }
        self.shown_at = self.shown_index(state).unwrap_or(0);
        self.position = self.shown_at as f32;
    }

    fn belongs(&self, window: &WindowInfo, state: &desktops::State) -> bool {
        match &self.mode {
            Mode::All => match self.shown_index(state) {
                Some(index) => on_desktop(window, state.desktops[index].id, index == state.current),
                // A minimized window has no live picture; it waits in the dock.
                None => !window.minimized && window.on_current_desktop,
            },
            Mode::Program(key) => {
                !window.minimized
                    && running_app(&window.app).is_some_and(|(found, _)| found == *key)
            }
        }
    }

    /// The grid of the windows that `belongs`, keeping the pictures in `kept`.
    fn lane_items(
        &self,
        windows: &[WindowInfo],
        belongs: impl Fn(&WindowInfo) -> bool,
        kept: &mut HashMap<WindowId, Thumbnail>,
        surface: SurfaceHandle,
        cx: &App,
    ) -> Vec<Item> {
        let scale = surface.scale();
        let origin = monitor_origin(surface);
        let theme = cx.global::<ui::Theme>();
        let area = self.grid_area(theme);
        let gap = f32::from(theme.overview_gap);
        let label = f32::from(theme.overview_label_height);

        let found: Vec<(&WindowInfo, Frame)> = windows
            .iter()
            .filter(|window| belongs(window))
            .filter_map(|window| Some((window, source_frame(window.id, scale, origin)?)))
            .collect();
        let sizes: Vec<(f32, f32)> = found
            .iter()
            .map(|(_, frame)| (frame.width, frame.height))
            .collect();
        let slots = layout::grid(&sizes, area, gap, label);

        // Back to front, so that the front window flies above the rest.
        let mut items: Vec<Item> = found
            .into_iter()
            .zip(slots)
            .rev()
            .map(|((window, source), slot)| Item {
                window: window.id,
                desktop: window.desktop,
                on_current_desktop: window.on_current_desktop,
                target: running_app(&window.app).map(|(_, target)| target),
                title: window.title.clone().into(),
                thumbnail: kept
                    .remove(&window.id)
                    .or_else(|| Thumbnail::register(surface, window.id).ok()),
                source,
                slot,
            })
            .collect();
        items.reverse();
        items
    }

    /// Brings the grid and the strip up to date, keeping the pictures that stay.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let Some(surface) = self.surface else {
            return;
        };
        let state = self.desktops(cx);
        self.sync_shown(&state);
        let windows = self.desktop.read(cx).snapshot.windows.clone();

        let mut kept: HashMap<WindowId, Thumbnail> = self
            .items
            .drain(..)
            .filter_map(|item| Some((item.window, item.thumbnail?)))
            .collect();
        self.items = self.lane_items(
            &windows,
            |window| self.belongs(window, &state),
            &mut kept,
            surface,
            cx,
        );

        self.rebuild_cards(&windows, surface, &state, cx);
        self.load_pictures(cx);
        cx.notify();
    }

    /// The places of the strip for `count` desktops, and the one of "add".
    fn strip(&self, count: usize, cx: &App) -> (Vec<Frame>, Frame) {
        let theme = cx.global::<ui::Theme>();
        let width = f32::from(theme.overview_card_width);
        let size = (width, width * self.screen.1 / self.screen.0);
        let margin = f32::from(theme.overview_margin);
        let area = Frame {
            x: margin,
            y: f32::from(theme.overview_strip_top),
            width: self.screen.0 - margin * 2.0,
            height: size.1,
        };
        layout::strip(count, area, size, f32::from(theme.overview_gap))
    }

    /// The desktops in the order the cards are shown in: the carried one at the
    /// place it would be dropped at, or the order it has just been dropped in.
    fn display_order(&self, state: &desktops::State) -> Vec<DesktopId> {
        let base: Vec<DesktopId> = state.desktops.iter().map(|desktop| desktop.id).collect();
        let carried = self.press.as_ref().filter(|press| press.dragging);
        if let (Some(press), Some(to)) = (carried, self.drag_to)
            && let Grabbed::Card(moved) = press.grabbed
            && let Some(from) = base.iter().position(|id| *id == moved)
        {
            return layout::moved(&base, from, to);
        }
        if let Some((order, since)) = &self.hint
            && since.elapsed() < HINT
            && same_set(order, &base)
        {
            return order.clone();
        }
        base
    }

    fn rebuild_cards(
        &mut self,
        windows: &[WindowInfo],
        surface: SurfaceHandle,
        state: &desktops::State,
        cx: &App,
    ) {
        let scale = surface.scale();
        let origin = monitor_origin(surface);
        let duration = cx.global::<ui::Theme>().overview_glide_duration;
        let before: HashMap<DesktopId, f32> = self
            .cards
            .iter()
            .map(|card| (card.desktop, card_x(card, duration)))
            .collect();
        let mut kept: HashMap<(DesktopId, WindowId), Thumbnail> = self
            .cards
            .drain(..)
            .flat_map(|card| {
                card.windows
                    .into_iter()
                    .map(move |(window, thumbnail, _)| ((card.desktop, window), thumbnail))
            })
            .collect();
        self.add = None;
        self.slots.clear();
        if self.mode != Mode::All || state.desktops.is_empty() {
            return;
        }
        let base: Vec<DesktopId> = state.desktops.iter().map(|desktop| desktop.id).collect();
        // Windows has reported the order it was given.
        if self.hint.as_ref().is_some_and(|(order, _)| *order == base) {
            self.hint = None;
        }
        let order = self.display_order(state);
        let (slots, add) = self.strip(order.len(), cx);
        self.add = Some(add);

        let screen = self.screen;
        let now = Instant::now();
        let cards = state
            .desktops
            .iter()
            .enumerate()
            .map(|(index, desktop)| {
                let place = order
                    .iter()
                    .position(|id| *id == desktop.id)
                    .unwrap_or(index);
                let frame = slots.get(place).copied().unwrap_or(add);
                let own = Frame {
                    x: 0.0,
                    y: 0.0,
                    ..frame
                };
                let current = index == state.current;
                let windows = windows
                    .iter()
                    .rev()
                    .filter(|window| on_desktop(window, desktop.id, current))
                    .filter_map(|window| {
                        let source = source_frame(window.id, scale, origin)?;
                        let place = layout::miniature(source, screen, own)?;
                        let thumbnail = kept
                            .remove(&(desktop.id, window.id))
                            .or_else(|| Thumbnail::register(surface, window.id).ok())?;
                        Some((window.id, thumbnail, place))
                    })
                    .collect();
                let glide = before
                    .get(&desktop.id)
                    .filter(|from| (**from - frame.x).abs() > 0.5)
                    .map(|from| (*from, now));
                Card {
                    desktop: desktop.id,
                    label: strings::desktop_name(index, &desktop.name).into(),
                    wallpaper: desktop.wallpaper.clone(),
                    frame,
                    glide,
                    windows,
                }
            })
            .collect();
        self.cards = cards;
        self.slots = slots;
    }

    /// Moves the cards to the places they belong in, with the carried one
    /// making room where it would be dropped.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::All || self.cards.is_empty() {
            return;
        }
        let state = self.desktops(cx);
        let duration = cx.global::<ui::Theme>().overview_glide_duration;
        let order = self.display_order(&state);
        let (slots, add) = self.strip(order.len(), cx);
        let now = Instant::now();
        for card in &mut self.cards {
            let Some(&frame) = order
                .iter()
                .position(|id| *id == card.desktop)
                .and_then(|place| slots.get(place))
            else {
                continue;
            };
            if (frame.x - card.frame.x).abs() > 0.5 {
                card.glide = Some((card_x(card, duration), now));
            }
            card.frame = frame;
        }
        self.slots = slots;
        self.add = Some(add);
        cx.notify();
    }

    /// Makes the pictures of a card the topmost ones, so that it can be carried
    /// over the others.
    fn raise_card(&mut self, desktop: DesktopId) {
        let Some(surface) = self.surface else {
            return;
        };
        let Some(card) = self.cards.iter_mut().find(|card| card.desktop == desktop) else {
            return;
        };
        for (window, thumbnail, _) in &mut card.windows {
            if let Ok(fresh) = Thumbnail::register(surface, *window) {
                *thumbnail = fresh;
            }
        }
    }

    /// Where the card being carried is, and which one it is.
    fn lifted(&self, theme: &ui::Theme) -> Option<(DesktopId, Frame)> {
        let press = self.press.as_ref().filter(|press| press.dragging)?;
        let Grabbed::Card(desktop) = press.grabbed else {
            return None;
        };
        let card = self.cards.iter().find(|card| card.desktop == desktop)?;
        let lift = theme.overview_lift_scale;
        Some((
            desktop,
            Frame {
                x: press.at.0 - press.grab.0 * lift,
                y: press.at.1 - press.grab.1 * lift,
                width: card.frame.width * lift,
                height: card.frame.height * lift,
            },
        ))
    }

    /// Gets the icons, names and wallpapers that are still missing.
    fn load_pictures(&mut self, cx: &mut Context<Self>) {
        let theme = cx.global::<ui::Theme>();
        // Twice the logical size covers scaling up to 200 %.
        let icon = f32::from(theme.overview_icon_size) as u32 * 2;
        let width = f32::from(theme.overview_card_width) * 2.0;
        let height = width * self.screen.1 / self.screen.0;

        let apps: Vec<AppTarget> = self
            .items
            .iter()
            .chain(self.others.iter().flat_map(|lane| lane.items.iter()))
            .filter_map(|item| item.target.clone())
            .filter(|target| self.requested_apps.insert(target.clone()))
            .collect();
        let wallpapers: Vec<PathBuf> = self
            .cards
            .iter()
            .filter_map(|card| card.wallpaper.clone())
            .filter(|path| self.requested_wallpapers.insert(path.clone()))
            .collect();

        if !apps.is_empty() {
            cx.spawn(async move |this, cx| {
                let loaded = cx
                    .background_executor()
                    .spawn(async move {
                        apps.into_iter()
                            .map(|target| {
                                let picture = platform::icons::app_icon(&target, icon)
                                    .inspect_err(|error| tracing::warn!(%error, ?target, "no icon"))
                                    .ok();
                                let name = platform::icons::display_name(&target);
                                (target, picture, name)
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    for (target, picture, name) in loaded {
                        if let Some(picture) = picture {
                            this.icons.insert(target.clone(), picture);
                        }
                        if let Some(name) = name {
                            this.names.insert(target, name.into());
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        if !wallpapers.is_empty() {
            cx.spawn(async move |this, cx| {
                let loaded = cx
                    .background_executor()
                    .spawn(async move {
                        wallpapers
                            .into_iter()
                            .filter_map(|path| {
                                let preview = platform::icons::image_preview(
                                    &path,
                                    width as u32,
                                    height as u32,
                                )
                                .inspect_err(|error| {
                                    tracing::warn!(%error, path = %path.display(), "no preview");
                                })
                                .ok()?;
                                Some((path, preview))
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.wallpapers.extend(loaded);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    // ---- desktops sliding under the strip ----

    /// The grids can slide: the desktops' overview is up, and not on its way in
    /// or out by fingers.
    fn turn_possible(&self) -> bool {
        matches!(self.phase, Phase::Open | Phase::Opening(..)) && self.mode == Mode::All
    }

    /// Fingers hold the grids.
    pub fn turning(&self) -> bool {
        matches!(self.turn, Some(Turn::Following { .. }))
    }

    /// Makes the grid of the desktop at `index` ready to slide in.
    fn ensure_lane(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(surface) = self.surface else {
            return;
        };
        let state = self.desktops(cx);
        if self.shown_index(&state) == Some(index)
            || self.others.iter().any(|lane| lane.index == index)
        {
            return;
        }
        let Some(info) = state.desktops.get(index) else {
            return;
        };
        let (id, current) = (info.id, index == state.current);
        let windows = self.desktop.read(cx).snapshot.windows.clone();
        let items = self.lane_items(
            &windows,
            |window| on_desktop(window, id, current),
            &mut HashMap::new(),
            surface,
            cx,
        );
        self.others.push(Lane { index, items });
        self.load_pictures(cx);
    }

    /// Fingers or keys began to move the desktops. True when the overview takes
    /// the movement; false when it has nothing to do with desktops.
    pub fn turn_begin(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.turn_possible() {
            return false;
        }
        let len = self.desktops(cx).desktops.len();
        if len < 2 || self.turning() {
            return true;
        }
        let base = match self.turn {
            Some(Turn::Settling { to, .. } | Turn::Waiting { to, .. }) => to,
            _ => self.shown_at,
        };
        for index in [base.checked_sub(1), Some(base), Some(base + 1)]
            .into_iter()
            .flatten()
        {
            self.ensure_lane(index, cx);
        }
        self.turn = Some(Turn::Following {
            base,
            origin: self.position - base as f32,
        });
        self.selected = None;
        self.press = None;
        cx.notify();
        true
    }

    /// `position` counts desktops from the one the swipe began on.
    pub fn turn_follow(&mut self, position: f32, cx: &mut Context<Self>) {
        let Some(Turn::Following { base, origin }) = self.turn else {
            return;
        };
        let len = self.desktops(cx).desktops.len();
        let resistance = cx.global::<ui::Theme>().switcher_resistance;
        let relative = resist(position, base > 0, base + 1 < len, resistance);
        self.position = base as f32 + origin + relative;
        cx.notify();
    }

    pub fn turn_release(&mut self, position: f32, velocity: f32, cx: &mut Context<Self>) {
        let Some(Turn::Following { base, .. }) = self.turn else {
            return;
        };
        let len = self.desktops(cx).desktops.len();
        let to = (base as isize + target(position, velocity) as isize).clamp(0, len as isize - 1)
            as usize;
        self.turn = Some(Turn::Settling {
            start: Instant::now(),
            from: self.position,
            to,
        });
        cx.notify();
    }

    /// Slides to the next desktop by itself; `step` is 1 or -1. True when the
    /// overview took it.
    pub fn turn_step(&mut self, step: i32, cx: &mut Context<Self>) -> bool {
        if !self.turn_possible() {
            return false;
        }
        let len = self.desktops(cx).desktops.len();
        let from = match self.turn {
            Some(Turn::Following { .. }) => return true,
            Some(Turn::Settling { to, .. } | Turn::Waiting { to, .. }) => to,
            None => self.shown_at,
        };
        if let Some(to) = from
            .checked_add_signed(step as isize)
            .filter(|index| *index < len)
        {
            self.turn_to(to, cx);
        }
        true
    }

    /// Slides to the desktop at `index`, however far it is.
    fn turn_to(&mut self, index: usize, cx: &mut Context<Self>) {
        self.ensure_lane(index, cx);
        self.turn = Some(Turn::Settling {
            start: Instant::now(),
            from: self.position,
            to: index,
        });
        self.selected = None;
        self.press = None;
        cx.notify();
    }

    /// The slide is over: the desktop slid to is the one shown, and Windows is
    /// asked to go there.
    fn turn_settled(&mut self, to: usize, cx: &mut Context<Self>) {
        let state = self.desktops(cx);
        let Some(info) = state.desktops.get(to) else {
            self.others.clear();
            self.turn = None;
            return;
        };
        if let Some(at) = self.others.iter().position(|lane| lane.index == to) {
            self.items = self.others.swap_remove(at).items;
            self.shown_at = to;
            self.shown = Some(info.id);
        }
        self.others.clear();
        self.position = to as f32;
        self.selected = None;
        cx.notify();
        if to == state.current {
            self.turn = None;
            return;
        }
        let since = Instant::now();
        self.turn = Some(Turn::Waiting { to, since });
        // Explorer takes the focus off the overview while it switches.
        self.calm_until = since + WAIT + CALM;
        desktops::switch_now(info.id);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WAIT).await;
            let _ = this.update(cx, |this, cx| {
                if matches!(this.turn, Some(Turn::Waiting { since: waiting, .. }) if waiting == since)
                {
                    this.arrived(cx);
                }
            });
        })
        .detach();
    }

    /// Ends a slide at once, where it was going.
    fn finish_turn(&mut self, cx: &mut Context<Self>) {
        match self.turn {
            Some(Turn::Settling { to, .. }) => self.turn_settled(to, cx),
            Some(Turn::Following { base, .. }) => self.turn_settled(base, cx),
            Some(Turn::Waiting { .. }) | None => {}
        }
    }

    /// Windows shows the desktop (or has not said it does, for too long): the
    /// grid shows what is really there, and the overview takes the focus back.
    fn arrived(&mut self, cx: &mut Context<Self>) {
        self.turn = None;
        self.shown = None;
        self.calm_until = Instant::now() + CALM;
        self.rebuild(cx);
        let Some(surface) = self.surface else {
            return;
        };
        cx.spawn(async move |_, cx| {
            for step in 0..2 {
                if step > 0 {
                    cx.background_executor().timer(REFOCUS).await;
                }
                surface.show_focused();
                // Raising the overview put it over the dock.
                let dock = cx.update(|cx| {
                    shell::dock(cx)
                        .and_then(|dock| dock.read_with(cx, |dock, _| dock.surface()).ok())
                });
                if let Some(Some(dock)) = dock {
                    dock.raise();
                }
            }
        })
        .detach();
    }

    /// The desktop the strip marks: the one the grid shows or is going to.
    fn marked_desktop(&self, state: &desktops::State) -> Option<DesktopId> {
        let index = match self.turn {
            Some(Turn::Settling { to, .. } | Turn::Waiting { to, .. }) => to,
            Some(Turn::Following { .. }) => self.position.round().max(0.0) as usize,
            None => self.shown_at,
        };
        state.desktops.get(index).map(|desktop| desktop.id)
    }

    // ---- pictures ----

    /// Moves the pictures to where they belong `progress` of the way into the
    /// overview.
    fn place_pictures(&self, progress: f32, theme: &ui::Theme) {
        let dragged = self.press.as_ref().filter(|press| press.dragging);
        let shrink = theme.overview_drag_scale;
        let stride = self.screen.0 + f32::from(theme.switcher_gap);
        let shift = |index: usize| (index as f32 - self.position) * stride;
        let dx = shift(self.shown_at);
        for item in &self.items {
            let Some(thumbnail) = &item.thumbnail else {
                continue;
            };
            let mut frame = layout::between(item.source, item.slot, progress);
            frame.x += dx;
            let mut opacity = 1.0;
            if let Some(press) = dragged
                && press.grabbed == Grabbed::Window(item.window)
            {
                // Smaller, with the point that was grabbed under the pointer.
                frame = Frame {
                    x: press.at.0 - (press.from.0 - item.slot.x) * shrink,
                    y: press.at.1 - (press.from.1 - item.slot.y) * shrink,
                    width: item.slot.width * shrink,
                    height: item.slot.height * shrink,
                };
                opacity = theme.overview_drag_opacity;
            }
            thumbnail.show(frame, opacity);
        }
        for lane in &self.others {
            let dx = shift(lane.index);
            for item in &lane.items {
                if let Some(thumbnail) = &item.thumbnail {
                    thumbnail.show(
                        Frame {
                            x: item.slot.x + dx,
                            ..item.slot
                        },
                        1.0,
                    );
                }
            }
        }

        let lifted = self.lifted(theme);
        let fade = progress.clamp(0.0, 1.0);
        for card in &self.cards {
            let frame = Frame {
                x: card_x(card, theme.overview_glide_duration),
                ..card.frame
            };
            for (_, thumbnail, place) in &card.windows {
                match lifted {
                    Some((desktop, big)) if desktop == card.desktop => {
                        // Carried along, as big as the card.
                        let k = big.width / card.frame.width;
                        thumbnail.show(
                            Frame {
                                x: big.x + place.x * k,
                                y: big.y + place.y * k,
                                width: place.width * k,
                                height: place.height * k,
                            },
                            1.0,
                        );
                    }
                    _ => {
                        let at = Frame {
                            x: frame.x + place.x,
                            y: frame.y + place.y,
                            ..*place
                        };
                        // What the carried card lies on is not drawn.
                        match lifted.map(|(_, cover)| layout::uncovered(at, cover)) {
                            None => thumbnail.show(at, fade),
                            Some(Some(part)) => thumbnail.show_part(at, part, fade),
                            Some(None) => thumbnail.hide(),
                        }
                    }
                }
            }
        }
    }

    fn item_at(&self, point: (f32, f32)) -> Option<WindowId> {
        self.items
            .iter()
            .find(|item| layout::contains(item.slot, point.0, point.1))
            .map(|item| item.window)
    }

    fn card_at(&self, point: (f32, f32)) -> Option<(usize, DesktopId)> {
        self.cards
            .iter()
            .enumerate()
            .find(|(_, card)| layout::contains(card.frame, point.0, point.1))
            .map(|(index, card)| (index, card.desktop))
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // The grids are on their way; there is nothing to take hold of.
        if self.turn.is_some() {
            return;
        }
        let point = at(event.position);
        let grabbed = match (self.item_at(point), self.card_at(point)) {
            (Some(window), _) => Grabbed::Window(window),
            (None, Some((_, desktop))) => Grabbed::Card(desktop),
            (None, None) => Grabbed::Background,
        };
        let duration = cx.global::<ui::Theme>().overview_glide_duration;
        let grab = match grabbed {
            Grabbed::Card(desktop) => self
                .cards
                .iter()
                .find(|card| card.desktop == desktop)
                .map_or((0.0, 0.0), |card| {
                    (point.0 - card_x(card, duration), point.1 - card.frame.y)
                }),
            _ => (0.0, 0.0),
        };
        self.press = Some(Press {
            grabbed,
            from: point,
            at: point,
            grab,
            dragging: false,
        });
        cx.notify();
    }

    /// Lets go of what is held without dropping it anywhere.
    fn cancel_press(&mut self, cx: &mut Context<Self>) {
        self.press = None;
        self.drag_to = None;
        self.arrange(cx);
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let point = at(event.position);
        let threshold = f32::from(cx.global::<ui::Theme>().overview_drag_threshold);
        // The release may have happened over another window.
        if event.pressed_button != Some(MouseButton::Left) && self.press.is_some() {
            self.cancel_press(cx);
        }
        let hovered = self.item_at(point);
        let mut started = None;
        match &mut self.press {
            Some(press) => {
                press.at = point;
                let moved = (point.0 - press.from.0).hypot(point.1 - press.from.1);
                if !press.dragging && moved > threshold && press.grabbed != Grabbed::Background {
                    press.dragging = true;
                    started = Some(press.grabbed);
                }
                if press.dragging {
                    cx.notify();
                }
            }
            None => {
                if hovered.is_some() && hovered != self.selected && self.turn.is_none() {
                    self.selected = hovered;
                    cx.notify();
                }
            }
        }
        if let Some(Grabbed::Card(desktop)) = started {
            let state = self.desktops(cx);
            self.drag_to = state.desktops.iter().position(|info| info.id == desktop);
            self.raise_card(desktop);
        }
        // The carried card falls into the place closest to its middle.
        let lifted = self.lifted(cx.global::<ui::Theme>());
        if let Some((_, frame)) = lifted {
            let to = layout::insertion(frame.x + frame.width / 2.0, &self.slots);
            if self.drag_to != Some(to) {
                self.drag_to = Some(to);
                self.arrange(cx);
            }
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(press) = self.press.take() else {
            return;
        };
        cx.notify();
        let point = at(event.position);
        if press.dragging {
            self.drop_on(press.grabbed, point, cx);
            return;
        }
        match press.grabbed {
            Grabbed::Window(window) => self.close(Some(window), cx),
            Grabbed::Card(desktop) => {
                let state = self.desktops(cx);
                match state.desktops.iter().position(|info| info.id == desktop) {
                    // The desktop shown: the overview has done its work.
                    Some(index) if index == self.shown_at => self.dismiss(cx),
                    Some(index) => self.turn_to(index, cx),
                    None => {}
                }
            }
            Grabbed::Background => self.dismiss(cx),
        }
    }

    /// A window dropped on a desktop moves there; a desktop dropped between
    /// others stays where it was dropped.
    fn drop_on(&mut self, grabbed: Grabbed, point: (f32, f32), cx: &mut Context<Self>) {
        match grabbed {
            Grabbed::Window(window) => {
                let Some((_, desktop)) = self.card_at(point) else {
                    return;
                };
                let own = self.items.iter().find(|item| item.window == window);
                if own.is_some_and(|item| item.desktop != Some(desktop)) {
                    desktops::move_window(window, desktop);
                }
            }
            Grabbed::Card(moved) => {
                let state = self.desktops(cx);
                let base: Vec<DesktopId> = state.desktops.iter().map(|info| info.id).collect();
                let from = base.iter().position(|id| *id == moved);
                if let (Some(from), Some(to)) = (from, self.drag_to.take())
                    && from != to
                {
                    // Shown in the new order until Windows says it has it.
                    self.hint = Some((layout::moved(&base, from, to), Instant::now()));
                    desktops::reorder(moved, to);
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(HINT).await;
                        let _ = this.update(cx, |this, cx| this.arrange(cx));
                    })
                    .detach();
                }
                self.arrange(cx);
            }
            Grabbed::Background => {}
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let direction = match event.keystroke.key.as_str() {
            "escape" => {
                // A card being carried is put back; the overview stays.
                if self.press.as_ref().is_some_and(|press| press.dragging) {
                    self.cancel_press(cx);
                } else {
                    self.dismiss(cx);
                }
                None
            }
            "enter" => {
                if let Some(window) = self.selected {
                    self.close(Some(window), cx);
                }
                None
            }
            "left" => Some(Direction::Left),
            "right" => Some(Direction::Right),
            "up" => Some(Direction::Up),
            "down" => Some(Direction::Down),
            _ => return,
        };
        if let Some(direction) = direction {
            let slots: Vec<Frame> = self.items.iter().map(|item| item.slot).collect();
            let index = self
                .items
                .iter()
                .position(|item| Some(item.window) == self.selected);
            // The first press selects the front window.
            let next = index.map_or(0, |index| layout::neighbor(&slots, index, direction));
            self.selected = self.items.get(next).map(|item| item.window);
            cx.notify();
        }
        cx.stop_propagation();
    }

    /// The frame around the selection, the labels and, for windows that may
    /// have no picture, their icons. `dx` is how far the grid has slid.
    fn item_decorations(
        &self,
        item: &Item,
        theme: &ui::Theme,
        progress: f32,
        dx: f32,
    ) -> AnyElement {
        let slot = Frame {
            x: item.slot.x + dx,
            ..item.slot
        };
        let border = theme.overview_highlight_width;
        let dragging = self.press.as_ref().is_some_and(|press| press.dragging);
        let selected = self.selected == Some(item.window) && !dragging;
        let icon = item
            .target
            .as_ref()
            .and_then(|target| self.icons.get(target));
        let name = item
            .target
            .as_ref()
            .and_then(|target| self.names.get(target))
            .unwrap_or(&item.title)
            .clone();
        let icon_size = theme.overview_icon_size;

        let highlight = selected.then(|| {
            div()
                .absolute()
                .left(px(slot.x) - border)
                .top(px(slot.y) - border)
                .w(px(slot.width) + border * 2.)
                .h(px(slot.height) + border * 2.)
                .border(border)
                .border_color(theme.accent)
                .rounded(theme.radius_button)
        });
        // Windows of other desktops are not always drawn.
        let placeholder = (!item.on_current_desktop || item.thumbnail.is_none()).then(|| {
            div()
                .absolute()
                .left(px(slot.x))
                .top(px(slot.y))
                .w(px(slot.width))
                .h(px(slot.height))
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.placeholder_bg)
                .children(icon.map(|path| img(path.clone()).size(icon_size * 2.)))
        });
        let label = div()
            .absolute()
            .left(px(slot.x))
            .top(px(slot.y + slot.height))
            .w(px(slot.width))
            .h(theme.overview_label_height)
            .flex()
            .items_center()
            .justify_center()
            .gap(theme.spacing * 2.)
            .children(icon.map(|path| img(path.clone()).size(icon_size).flex_none()))
            .child(div().min_w(px(0.)).truncate().child(name));

        div()
            .opacity(progress.clamp(0.0, 1.0))
            .children(highlight)
            .children(placeholder)
            .child(label)
            .into_any_element()
    }

    /// The words for a desktop without windows, `dx` away from the middle.
    fn empty_label(&self, theme: &ui::Theme, dx: f32) -> AnyElement {
        let area = self.grid_area(theme);
        div()
            .absolute()
            .left(px(area.x + dx))
            .top(px(area.y + area.height / 2.0))
            .w(px(area.width))
            .flex()
            .justify_center()
            .text_color(theme.text_secondary)
            .child(strings::get().no_windows)
            .into_any_element()
    }

    /// One desktop of the strip, drawn in `frame`.
    fn card_element(
        &self,
        index: usize,
        card: &Card,
        frame: Frame,
        look: Look,
        progress: f32,
        theme: &ui::Theme,
    ) -> AnyElement {
        let border = theme.overview_highlight_width;
        let picture = card
            .wallpaper
            .as_ref()
            .and_then(|path| self.wallpapers.get(path))
            .map(|path| {
                img(path.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Cover)
            });
        let outline = div()
            .absolute()
            .left(px(frame.x) - border)
            .top(px(frame.y) - border)
            .w(px(frame.width) + border * 2.)
            .h(px(frame.height) + border * 2.)
            .border(border)
            .rounded(theme.radius_button);
        let outline = if look != Look::Plain {
            outline.border_color(theme.accent)
        } else {
            outline.border_color(theme.panel_border)
        };
        let closable = look != Look::Carried && self.cards.len() > 1;
        let close = closable.then(|| {
            let desktop = card.desktop;
            let hover_bg = theme.hover_bg;
            div()
                .id(("close-desktop", index))
                .flex_none()
                .size(theme.topbar_item_height)
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radius_control)
                .font_family(ui::ICON_FONT)
                .text_color(theme.text_secondary)
                .hover(move |style| style.bg(hover_bg))
                .child("\u{E711}")
                // Not the background: the overview stays open.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, _| desktops::remove(desktop))
        });
        let name = div()
            .absolute()
            .left(px(frame.x))
            .top(px(frame.y + frame.height) + border)
            .w(px(frame.width))
            .flex()
            .items_center()
            .justify_center()
            .gap(theme.spacing)
            .child(div().min_w(px(0.)).truncate().child(card.label.clone()))
            .children(close);
        let mut face = div()
            .absolute()
            .left(px(frame.x))
            .top(px(frame.y))
            .w(px(frame.width))
            .h(px(frame.height))
            .overflow_hidden()
            .bg(theme.placeholder_bg)
            .children(picture);
        if look == Look::Carried {
            face = face.shadow(vec![BoxShadow {
                color: theme.overview_lift_shadow,
                offset: point(px(0.), px(8.)),
                blur_radius: theme.overview_lift_shadow_blur,
                spread_radius: px(0.),
                inset: false,
            }]);
        }
        div()
            .opacity(progress.clamp(0.0, 1.0))
            .child(face)
            .child(outline)
            .child(name)
            .into_any_element()
    }

    fn card_elements(&self, progress: f32, cx: &App) -> Vec<AnyElement> {
        let theme = cx.global::<ui::Theme>();
        let state = &self.desktop.read(cx).desktops;
        let marked = self.marked_desktop(state);
        // The card a dragged window is over.
        let target = self
            .press
            .as_ref()
            .filter(|press| press.dragging && matches!(press.grabbed, Grabbed::Window(_)))
            .and_then(|press| self.card_at(press.at))
            .map(|(_, desktop)| desktop);
        let lifted = self.lifted(theme);

        let mut elements = Vec::new();
        let mut carried = None;
        for (index, card) in self.cards.iter().enumerate() {
            let is_marked = marked == Some(card.desktop) || target == Some(card.desktop);
            let look = if is_marked { Look::Marked } else { Look::Plain };
            if let Some((desktop, big)) = lifted
                && desktop == card.desktop
            {
                carried = Some(self.card_element(index, card, big, Look::Carried, progress, theme));
                continue;
            }
            let frame = Frame {
                x: card_x(card, theme.overview_glide_duration),
                ..card.frame
            };
            elements.push(self.card_element(index, card, frame, look, progress, theme));
        }
        // On top of the others.
        elements.extend(carried);

        if let Some(frame) = self.add {
            let hover_bg = theme.hover_bg;
            elements.push(
                div()
                    .id("add-desktop")
                    .absolute()
                    .left(px(frame.x))
                    .top(px(frame.y))
                    .w(px(frame.width))
                    .h(px(frame.height))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius_button)
                    .border_1()
                    .border_color(theme.panel_border)
                    .bg(theme.placeholder_bg)
                    .opacity(progress.clamp(0.0, 1.0))
                    .font_family(ui::ICON_FONT)
                    .text_size(theme.overview_icon_size)
                    .hover(move |style| style.bg(hover_bg))
                    .child("\u{E710}")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, _| desktops::add())
                    .into_any_element(),
            );
        }
        elements
    }
}

/// Tells the rest of the shell, so that an auto-hiding dock can come back.
fn announce(visible: bool, cx: &mut App) {
    cx.update_default_global(|shell: &mut Shell, _| shell.overview_visible = visible);
    cx.defer(|cx| {
        if let Some(dock) = shell::dock(cx) {
            let _ = dock.update(cx, |dock, cx| dock.overlay_changed(cx));
        }
    });
}

impl Render for OverviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let duration = cx.global::<ui::Theme>().overview_duration;
        let overshoot = cx.global::<ui::Theme>().overview_overshoot;
        let progress = match self.phase {
            Phase::Hidden => 0.0,
            Phase::Open => 1.0,
            Phase::Following(at) => at,
            Phase::Opening(start, from) => {
                let time = progress(start, duration);
                if time < 1.0 {
                    window.request_animation_frame();
                    from + (1.0 - from) * layout::ease_out_back(time, overshoot)
                } else {
                    self.phase = Phase::Open;
                    1.0
                }
            }
            Phase::Closing(start, focus, from) => {
                let time = progress(start, duration);
                if time < 1.0 {
                    window.request_animation_frame();
                } else {
                    let this = cx.weak_entity();
                    cx.defer(move |cx| {
                        let _ = this.update(cx, |this, cx| this.hide_now(focus, cx));
                    });
                }
                from * (1.0 - ease_out_quint()(time))
            }
        };
        if matches!(self.phase, Phase::Opening(..) | Phase::Closing(..)) {
            self.frames.drawn();
        } else {
            self.frames.finished("overview");
        }

        if let Some(Turn::Settling { start, from, to }) = self.turn {
            let slide = cx.global::<ui::Theme>().switcher_duration;
            let time = progress_of(start, slide);
            self.position = from + (to as f32 - from) * ease_out_quint()(time);
            if time < 1.0 {
                window.request_animation_frame();
            } else {
                let this = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |this, cx| {
                        if matches!(this.turn, Some(Turn::Settling { .. })) {
                            this.turn_settled(to, cx);
                        }
                    });
                });
            }
        }
        let glide = cx.global::<ui::Theme>().overview_glide_duration;
        if self.cards.iter().any(|card| gliding(card, glide)) {
            window.request_animation_frame();
        }

        if !matches!(self.phase, Phase::Hidden) {
            self.place_pictures(progress, cx.global::<ui::Theme>());
        }

        let cards = self.card_elements(progress, cx);
        let theme = cx.global::<ui::Theme>();
        let stride = self.screen.0 + f32::from(theme.switcher_gap);
        let shift = |index: usize| (index as f32 - self.position) * stride;
        let mut decorations: Vec<AnyElement> = self
            .items
            .iter()
            .map(|item| self.item_decorations(item, theme, progress, shift(self.shown_at)))
            .collect();
        let mut empty: Vec<AnyElement> = Vec::new();
        if self.items.is_empty() {
            empty.push(self.empty_label(theme, shift(self.shown_at)));
        }
        for lane in &self.others {
            let dx = shift(lane.index);
            decorations.extend(
                lane.items
                    .iter()
                    .map(|item| self.item_decorations(item, theme, progress, dx)),
            );
            if lane.items.is_empty() {
                empty.push(self.empty_label(theme, dx));
            }
        }
        let heading = match &self.mode {
            Mode::All => None,
            Mode::Program(_) => self
                .items
                .first()
                .and_then(|item| item.target.as_ref())
                .and_then(|target| self.names.get(target))
                .cloned(),
        };

        div()
            .id("overview")
            .relative()
            .size_full()
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .bg(theme.overview_bg)
                    .opacity(progress.clamp(0.0, 1.0)),
            )
            .children(heading.map(|name| {
                div()
                    .absolute()
                    .w_full()
                    .h(theme.overview_heading_height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(theme.heading_text_size)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(name)
            }))
            .children(cards)
            .children(decorations)
            .children(empty)
    }
}

fn progress_of(start: Instant, duration: Duration) -> f32 {
    progress(start, duration)
}
