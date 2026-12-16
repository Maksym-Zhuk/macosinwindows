//! Windows does not always say that the pointer has left a window: one that
//! flies out fast leaves the last icon lit and its tooltip standing. GPUI only
//! clears that on a move, so a move outside the window is sent for it.

use gpui::{App, Bounds, InputEvent as _, MouseMoveEvent, Window, point, px};

/// Call when drawing a window that shows hover: forgets the pointer if the
/// window is no longer under it.
pub fn forget_if_left(window: &mut Window, cx: &mut App) {
    if window.is_window_hovered() || cx.has_active_drag() {
        return;
    }
    let inside = Bounds::new(point(px(0.), px(0.)), window.viewport_size())
        .contains(&window.mouse_position());
    if !inside {
        return;
    }
    // Not from inside the frame being drawn.
    window.defer(cx, |window, cx| {
        let outside = MouseMoveEvent {
            position: point(px(-1.), px(-1.)),
            pressed_button: None,
            modifiers: window.modifiers(),
        };
        window.dispatch_event(outside.to_platform_input(), cx);
    });
}
