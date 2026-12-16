//! Live pictures of a program's windows over its dock icon. They are a small
//! window of their own that never takes the focus; the pictures are drawn by
//! the compositor on top of it (`platform::thumbnails`), so the header with
//! the name and the close button sits above each picture, not on it.

use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    App, AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    WeakEntity, Window, WindowHandle, div, img, point, px, size,
};
use platform::thumbnails::Thumbnail;
use platform::window_ops::{self, Frame};
use platform::window_style::SurfaceHandle;
use platform::windows_tracker::WindowId;

use super::view::DockView;
use super::{prepare_surface, surface_options};

/// Cards narrower than this are not worth drawing.
const MIN_CARD: f32 = 96.0;

/// A window of the program.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub id: WindowId,
    pub title: SharedString,
    pub minimized: bool,
    pub active: bool,
}

/// The sizes the cards are drawn with, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub card: f32,
    pub thumb: f32,
    pub header: f32,
    pub gap: f32,
}

impl Metrics {
    pub fn of(theme: &ui::Theme) -> Self {
        Self {
            card: theme.preview_card_width.into(),
            thumb: theme.preview_thumb_height.into(),
            header: theme.preview_header_height.into(),
            gap: theme.preview_gap.into(),
        }
    }
}

/// How the cards lie in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub width: f32,
    pub height: f32,
    pub card: f32,
    pub thumb: f32,
    pub header: f32,
    pub gap: f32,
}

/// The window for `count` cards in a row, no wider than `available`: the cards
/// narrow, with their pictures, when they would not fit.
pub fn plan(count: usize, available: f32, metrics: Metrics) -> Plan {
    let count = count.max(1) as f32;
    let Metrics {
        card,
        thumb,
        header,
        gap,
    } = metrics;
    let wanted = gap + count * (card + gap);
    let (card, thumb) = if wanted <= available {
        (card, thumb)
    } else {
        let fitted = ((available - gap) / count - gap).max(MIN_CARD);
        (fitted, thumb * fitted / card)
    };
    Plan {
        width: gap + count * (card + gap),
        height: gap + header + thumb + gap,
        card,
        thumb,
        header,
        gap,
    }
}

impl Plan {
    /// The place of the picture of card `index`, relative to the window.
    pub fn picture(&self, index: usize) -> Frame {
        Frame {
            x: self.gap + index as f32 * (self.card + self.gap),
            y: self.gap + self.header,
            width: self.card,
            height: self.thumb,
        }
    }
}

/// The biggest rectangle of the source's shape that fits in `place`, centred.
pub fn fit(source: (f32, f32), place: Frame) -> Frame {
    let (width, height) = source;
    if width <= 0.0 || height <= 0.0 {
        return place;
    }
    let scale = (place.width / width).min(place.height / height);
    let (fitted_width, fitted_height) = (width * scale, height * scale);
    Frame {
        x: place.x + (place.width - fitted_width) / 2.0,
        y: place.y + (place.height - fitted_height) / 2.0,
        width: fitted_width,
        height: fitted_height,
    }
}

/// Where the window goes: beside the icon, away from the dock, and kept on the
/// screen. `along` is the middle of the icon along the edge of its dock.
pub fn place(
    dock: Bounds<gpui::Pixels>,
    position: config::DockPosition,
    along: f32,
    (width, height): (f32, f32),
    gap: f32,
    screen: Bounds<gpui::Pixels>,
) -> (f32, f32) {
    let (left, top) = (f32::from(screen.origin.x), f32::from(screen.origin.y));
    let (right, bottom) = (f32::from(screen.right()), f32::from(screen.bottom()));
    let (dock_x, dock_y) = (f32::from(dock.origin.x), f32::from(dock.origin.y));
    let (dock_w, dock_h) = (f32::from(dock.size.width), f32::from(dock.size.height));
    let _ = dock_h;
    let (x, y) = match position {
        config::DockPosition::Bottom => (along - width / 2.0, dock_y - gap - height),
        config::DockPosition::Left => (dock_x + dock_w + gap, along - height / 2.0),
        config::DockPosition::Right => (dock_x - gap - width, along - height / 2.0),
    };
    (
        x.min(right - width - gap).max(left + gap),
        y.min(bottom - height - gap).max(top + gap),
    )
}

/// What the window shows.
pub struct Content {
    pub cards: Vec<Card>,
    pub icon: Option<PathBuf>,
}

pub struct PreviewsView {
    content: Content,
    plan: Plan,
    surface: Option<SurfaceHandle>,
    /// The pictures; none until the window has appeared.
    thumbs: Vec<Option<Thumbnail>>,
    shown: bool,
    dock: WeakEntity<DockView>,
}

/// Opens the window; the pictures come once it has faded in.
pub fn open(
    content: Content,
    plan: Plan,
    bounds: Bounds<gpui::Pixels>,
    offset: (f32, f32),
    dock: WeakEntity<DockView>,
    cx: &mut App,
) -> Task<anyhow::Result<WindowHandle<PreviewsView>>> {
    let theme = cx.global::<ui::Theme>().clone();
    cx.open_window(surface_options(bounds), move |window, cx| {
        let surface = prepare_surface(window, bounds, cx);
        crate::motion::remember(window.window_handle().window_id(), offset, cx);
        if let Some(surface) = surface {
            let at = (bounds.origin.x.into(), bounds.origin.y.into());
            let theme = theme.clone();
            cx.foreground_executor()
                .spawn(async move { crate::motion::appear(surface, at, offset, &theme) })
                .detach();
        }
        let wait = theme.motion_open;
        cx.new(|cx| PreviewsView::new(content, plan, surface, dock, wait, cx))
    })
}

/// Takes the pictures off first, so that they do not stay on a fading window.
pub fn close(window: WindowHandle<PreviewsView>, cx: &mut App) {
    // The window may already be gone; nothing to do then.
    let _ = window.update(cx, |view, window, cx| {
        view.thumbs.clear();
        view.shown = false;
        crate::motion::leave(window, cx);
    });
}

impl PreviewsView {
    fn new(
        content: Content,
        plan: Plan,
        surface: Option<SurfaceHandle>,
        dock: WeakEntity<DockView>,
        wait: Duration,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.shown = true;
                this.register();
                cx.notify();
            });
        })
        .detach();
        Self {
            content,
            plan,
            surface,
            thumbs: Vec::new(),
            shown: false,
            dock,
        }
    }

    /// Takes new cards, and a new window size for them.
    pub fn set(&mut self, content: Content, plan: Plan, cx: &mut Context<Self>) {
        self.content = content;
        self.plan = plan;
        if self.shown {
            self.register();
        }
        cx.notify();
    }

    pub fn cards(&self) -> &[Card] {
        &self.content.cards
    }

    pub fn surface(&self) -> Option<SurfaceHandle> {
        self.surface
    }

    fn register(&mut self) {
        let Some(surface) = self.surface else {
            return;
        };
        self.thumbs = self
            .content
            .cards
            .iter()
            .enumerate()
            .map(|(index, card)| {
                // A minimized window has no live picture.
                let thumb = (!card.minimized)
                    .then(|| Thumbnail::register(surface, card.id).ok())
                    .flatten()?;
                let source = window_ops::frame(card.id).map_or((0.0, 0.0), |f| (f.width, f.height));
                thumb.show(fit(source, self.plan.picture(index)), 1.0);
                Some(thumb)
            })
            .collect();
    }
}

impl Render for PreviewsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let theme = cx.global::<ui::Theme>();
        let plan = self.plan;
        let big = px((plan.thumb * 0.4).min(64.0));
        let cards: Vec<_> = self
            .content
            .cards
            .iter()
            .enumerate()
            .map(|(index, card)| {
                let id = card.id;
                let icon = self.content.icon.clone();
                let close = div()
                    .id(("close", index))
                    .size(px(plan.header - 8.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius_control)
                    .font_family(ui::ICON_FONT)
                    .text_size(theme.text_size)
                    .hover(|style| style.bg(theme.pressed_bg))
                    .child(ui::glyph::CANCEL)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        window_ops::close(id);
                    }));
                let header = div()
                    .h(px(plan.header))
                    .px(theme.spacing * 2.)
                    .flex()
                    .items_center()
                    .gap(theme.spacing * 2.)
                    .children(
                        icon.clone()
                            .map(|path| img(path).size(px(plan.header - 14.0)).flex_none()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .child(card.title.clone()),
                    )
                    .child(close);
                let picture = div()
                    .h(px(plan.thumb))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_minimized(card.minimized, icon, big);
                let base = div()
                    .id(("card", index))
                    .w(px(plan.card))
                    .flex_none()
                    .rounded(theme.radius_button)
                    .border_1()
                    .border_color(if card.active {
                        theme.accent
                    } else {
                        theme.panel_border
                    })
                    .hover(|style| style.bg(theme.hover_bg))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.dock.update(cx, |dock, cx| dock.show_window(id, cx));
                    }));
                base.child(header).child(picture)
            })
            .collect();
        div()
            .size_full()
            .p(px(plan.gap))
            .flex()
            .gap(px(plan.gap))
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_panel)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .children(cards)
    }
}

/// The program's icon stands in for the picture of a window with none.
trait Placeholder: gpui::Styled + gpui::ParentElement + Sized {
    fn when_minimized(self, minimized: bool, icon: Option<PathBuf>, size: gpui::Pixels) -> Self {
        match (minimized, icon) {
            (true, Some(icon)) => self.child(img(icon).size(size)),
            _ => self,
        }
    }
}

impl<T: gpui::Styled + gpui::ParentElement> Placeholder for T {}

/// The size a window gets for `count` cards, kept inside the screen.
pub fn window_size(count: usize, screen: Bounds<gpui::Pixels>, theme: &ui::Theme) -> Plan {
    let shown = count.min(theme.preview_max_cards);
    plan(
        shown,
        f32::from(screen.size.width) - f32::from(theme.preview_gap) * 2.0,
        Metrics::of(theme),
    )
}

/// The bounds of the window at `at`.
pub fn bounds_at(at: (f32, f32), plan: Plan) -> Bounds<gpui::Pixels> {
    Bounds::new(
        point(px(at.0), px(at.1)),
        size(px(plan.width), px(plan.height)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const METRICS: Metrics = Metrics {
        card: 200.0,
        thumb: 120.0,
        header: 30.0,
        gap: 8.0,
    };

    #[test]
    fn cards_stand_in_a_row() {
        let plan = plan(3, 1900.0, METRICS);
        assert_eq!(plan.width, 8.0 + 3.0 * 208.0);
        assert_eq!(plan.height, 8.0 + 30.0 + 120.0 + 8.0);
        assert_eq!(plan.picture(0).x, 8.0);
        assert_eq!(plan.picture(2).x, 8.0 + 2.0 * 208.0);
        assert_eq!(plan.picture(1).y, 38.0);
    }

    #[test]
    fn many_cards_narrow_to_fit_the_screen() {
        let narrow = plan(8, 1000.0, METRICS);
        assert!(narrow.width <= 1000.0);
        assert!(narrow.card < 200.0 && narrow.card >= MIN_CARD);
        // The picture keeps its shape.
        assert!((narrow.thumb / narrow.card - 0.6).abs() < 1e-4);
        // Never narrower than a card can be read.
        assert_eq!(plan(30, 600.0, METRICS).card, MIN_CARD);
    }

    #[test]
    fn a_picture_keeps_the_shape_of_its_window() {
        let place = Frame {
            x: 10.0,
            y: 20.0,
            width: 200.0,
            height: 120.0,
        };
        // Wide window: fills the width.
        let wide = fit((1920.0, 600.0), place);
        assert_eq!(wide.width, 200.0);
        assert!((wide.height - 62.5).abs() < 1e-3);
        assert!((wide.y - (20.0 + (120.0 - wide.height) / 2.0)).abs() < 1e-3);
        // Tall window: fills the height.
        let tall = fit((600.0, 1200.0), place);
        assert_eq!(tall.height, 120.0);
        assert!((tall.x - (10.0 + (200.0 - tall.width) / 2.0)).abs() < 1e-3);
        // Nothing known: the whole place.
        assert_eq!(fit((0.0, 0.0), place), place);
    }

    #[test]
    fn the_window_stays_beside_the_icon_and_on_the_screen() {
        let screen = Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.)));
        let dock = Bounds::new(point(px(800.), px(1000.)), size(px(300.), px(68.)));
        let (x, y) = place(
            dock,
            config::DockPosition::Bottom,
            850.0,
            (400.0, 170.0),
            8.0,
            screen,
        );
        assert_eq!((x, y), (650.0, 1000.0 - 8.0 - 170.0));
        // Near the left edge it is pushed in.
        let (x, _) = place(
            dock,
            config::DockPosition::Bottom,
            50.0,
            (400.0, 170.0),
            8.0,
            screen,
        );
        assert_eq!(x, 8.0);
        let left = Bounds::new(point(px(8.), px(300.)), size(px(68.), px(400.)));
        let (x, y) = place(
            left,
            config::DockPosition::Left,
            500.0,
            (400.0, 170.0),
            8.0,
            screen,
        );
        assert_eq!((x, y), (84.0, 415.0));
    }
}
