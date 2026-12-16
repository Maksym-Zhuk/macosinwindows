//! The tooltip is a separate window because the dock window is only as large
//! as the panel and GPUI cannot draw outside it.

use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Pixels, SharedString, Task, WindowHandle, point,
    px, size,
};

use super::{prepare_surface, surface_options};

const HEIGHT: f32 = 30.0;
const GAP: f32 = 8.0;
const CHAR_WIDTH: f32 = 7.0;
const SIDE_PADDING: f32 = 24.0;

/// Where a tooltip stands, by the icon it names.
#[derive(Debug, Clone, Copy)]
pub enum Anchor {
    /// Centred on `center_x`, just above `top`.
    Above { center_x: Pixels, top: Pixels },
    /// Just right of `left`, centred on `center_y`.
    Right { left: Pixels, center_y: Pixels },
    /// Just left of `right`, centred on `center_y`.
    Left { right: Pixels, center_y: Pixels },
}

/// Opens a tooltip at the anchor. The task must be awaited, never blocked on:
/// it runs on the UI thread.
pub fn open(
    text: SharedString,
    anchor: Anchor,
    cx: &mut App,
) -> Task<anyhow::Result<WindowHandle<ui::TooltipView>>> {
    let width = px(text.chars().count() as f32 * CHAR_WIDTH + SIDE_PADDING);
    let theme = cx.global::<ui::Theme>().clone();
    let half = f32::from(theme.motion_offset) / 2.0;
    let (origin, offset) = match anchor {
        Anchor::Above { center_x, top } => (
            point(center_x - width / 2., top - px(HEIGHT + GAP)),
            (0.0, half),
        ),
        Anchor::Right { left, center_y } => (
            point(left + px(GAP), center_y - px(HEIGHT / 2.0)),
            (-half, 0.0),
        ),
        Anchor::Left { right, center_y } => (
            point(right - width - px(GAP), center_y - px(HEIGHT / 2.0)),
            (half, 0.0),
        ),
    };
    let bounds = Bounds::new(origin, size(width, px(HEIGHT)));
    cx.open_window(surface_options(bounds), move |window, cx| {
        let surface = prepare_surface(window, bounds, cx);
        crate::motion::remember(window.window_handle().window_id(), offset, cx);
        if let Some(surface) = surface {
            // After the window has been placed.
            let at = (bounds.origin.x.into(), bounds.origin.y.into());
            cx.foreground_executor()
                .spawn(async move { crate::motion::appear(surface, at, offset, &theme) })
                .detach();
        }
        cx.new(|_| ui::TooltipView { text })
    })
}

pub fn close(window: AnyWindowHandle, cx: &mut App) {
    // The window may already be gone; nothing to do then.
    let _ = window.update(cx, |_, window, cx| crate::motion::leave(window, cx));
}
