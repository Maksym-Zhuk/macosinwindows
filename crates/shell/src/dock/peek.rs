//! A program asks for attention while the dock is hidden: its icon rises from the
//! bottom edge where it stands in the dock, hops and goes back. The dock itself
//! stays where it is.

use std::f32::consts::PI;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use config::DockPosition;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, DisplayId, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    TaskExt as _, WeakEntity, Window, WindowBackgroundAppearance, WindowOptions, div,
    ease_out_quint, img, point, px, size,
};
use platform::window_style::SurfaceHandle;

use super::view::DockView;
use super::{prepare_surface, surface_options};

/// How often the icon is moved while it travels.
const FRAME: Duration = Duration::from_millis(16);
/// The icon hops this many times once it is up.
const HOPS: u32 = 2;

/// The icon that comes up, and where from.
pub struct Peek {
    pub icon: Option<PathBuf>,
    pub icon_size: f32,
    pub slot: f32,
    pub position: DockPosition,
    /// Where the icon stands in the dock, along the edge.
    pub center: f32,
    /// The screen edge it rises from.
    pub edge: f32,
    /// How far it rises: the slot and the gap the dock keeps from the edge.
    pub lift: f32,
    pub display: Option<DisplayId>,
    pub dock: WeakEntity<DockView>,
    pub key: String,
}

/// How long each part of the show takes, from the theme.
#[derive(Debug, Clone, Copy)]
struct Timing {
    rise: Duration,
    hop: Duration,
    hold: Duration,
    fall: Duration,
    hop_height: f32,
    lift: f32,
}

/// How far above the edge the icon is, `elapsed` into the show; `None` when it
/// has gone.
fn lift_at(elapsed: Duration, timing: &Timing) -> Option<f32> {
    let (rise, hop) = (timing.rise.as_secs_f32(), timing.hop.as_secs_f32());
    let hops = hop * HOPS as f32;
    let (hold, fall) = (timing.hold.as_secs_f32(), timing.fall.as_secs_f32());
    let time = elapsed.as_secs_f32();
    if time < rise {
        return Some(timing.lift * ease_out_quint()(time / rise));
    }
    let time = time - rise;
    if time < hops {
        let phase = (time / hop).fract();
        return Some(timing.lift + (phase * PI).sin() * timing.hop_height);
    }
    let time = time - hops;
    if time < hold {
        return Some(timing.lift);
    }
    let time = time - hold;
    (time < fall).then(|| timing.lift * (1.0 - time / fall))
}

/// Where the icon's window is when it has risen `lift` from the edge.
fn place_at(position: DockPosition, center: f32, edge: f32, slot: f32, lift: f32) -> (f32, f32) {
    let along = center - slot / 2.0;
    match position {
        DockPosition::Bottom => (along, edge - lift),
        DockPosition::Left => (edge - slot + lift, along),
        DockPosition::Right => (edge - lift, along),
    }
}

/// Opens the icon's window; it closes itself when the show is over.
pub fn open(peek: Peek, cx: &mut App) {
    let (x, y) = place_at(peek.position, peek.center, peek.edge, peek.slot, 0.0);
    let bounds = Bounds::new(point(px(x), px(y)), size(px(peek.slot), px(peek.slot)));
    let options = WindowOptions {
        display_id: peek.display,
        window_background: WindowBackgroundAppearance::Transparent,
        ..surface_options(bounds)
    };
    cx.open_window(options, move |window, cx| {
        let surface = prepare_surface(window, bounds, cx);
        let handle = window.window_handle();
        cx.new(|cx| PeekView::new(peek, surface, handle, cx))
    })
    .detach_and_log_err(cx);
}

struct PeekView {
    icon: Option<PathBuf>,
    icon_size: f32,
    slot: f32,
    dock: WeakEntity<DockView>,
    key: String,
}

impl PeekView {
    fn new(
        peek: Peek,
        surface: Option<SurfaceHandle>,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(surface) = surface {
            let theme = cx.global::<ui::Theme>();
            let timing = Timing {
                rise: theme.slide_duration * 2,
                hop: theme.bounce_duration,
                hold: theme.peek_hold,
                fall: theme.slide_duration,
                hop_height: theme.bounce_height.into(),
                lift: peek.lift,
            };
            let (position, center, edge, slot) = (peek.position, peek.center, peek.edge, peek.slot);
            cx.spawn(async move |_, cx| {
                let start = Instant::now();
                while let Some(lift) = lift_at(start.elapsed(), &timing) {
                    // Moving sends messages to the window: outside updates.
                    let (x, y) = place_at(position, center, edge, slot, lift);
                    surface.move_to(x, y);
                    cx.background_executor().timer(FRAME).await;
                }
                // Already gone if it was clicked.
                cx.update(|cx| {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                });
            })
            .detach();
        }
        Self {
            icon: peek.icon,
            icon_size: peek.icon_size,
            slot: peek.slot,
            dock: peek.dock,
            key: peek.key,
        }
    }
}

impl Render for PeekView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let theme = cx.global::<ui::Theme>();
        div()
            .id("peek")
            .size(px(self.slot))
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_panel)
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.panel_border)
            .children(
                self.icon
                    .clone()
                    .map(|path| img(path).size(px(self.icon_size))),
            )
            .child(
                div()
                    .absolute()
                    .bottom(theme.indicator_offset)
                    .left((px(self.slot) - theme.indicator_active_width) / 2.)
                    .w(theme.indicator_active_width)
                    .h(theme.indicator_height)
                    .rounded(theme.indicator_height / 2.)
                    .bg(theme.attention),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                let key = this.key.clone();
                let _ = this.dock.update(cx, |dock, cx| dock.activate_key(&key, cx));
                window.remove_window();
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing() -> Timing {
        Timing {
            rise: Duration::from_millis(300),
            hop: Duration::from_millis(400),
            hold: Duration::from_millis(1000),
            fall: Duration::from_millis(150),
            hop_height: 6.0,
            lift: 60.0,
        }
    }

    fn at(milliseconds: u64) -> Option<f32> {
        lift_at(Duration::from_millis(milliseconds), &timing())
    }

    #[test]
    fn the_icon_rises_hops_stays_and_goes() {
        assert_eq!(at(0), Some(0.0));
        let rising = at(150).unwrap();
        assert!(rising > 0.0 && rising < 60.0);
        // A hop lifts it above the height it rose to, and lands on it.
        assert!(at(300 + 200).unwrap() > 60.0);
        assert!((at(300 + 400).unwrap() - 60.0).abs() < 0.01);
        assert_eq!(at(300 + 800 + 500), Some(60.0));
        let falling = at(300 + 800 + 1000 + 75).unwrap();
        assert!(falling > 0.0 && falling < 60.0);
        assert_eq!(at(300 + 800 + 1000 + 150), None);
    }
}
