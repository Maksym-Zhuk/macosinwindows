//! A horizontal slider for values from 0 to 100.

use gpui::{
    Bounds, Context, EventEmitter, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement as _, Pixels, Render, Styled as _, Window,
    canvas, div, relative,
};

use crate::Theme;

/// The user moved the slider to this value.
pub struct Moved(pub u8);

pub struct Slider {
    value: u8,
    /// Where the track was drawn, to turn the pointer into a value.
    bounds: Bounds<Pixels>,
    dragging: bool,
}

impl EventEmitter<Moved> for Slider {}

/// The value under the pointer at `x`, for a track from `left` of `width`.
fn value_at(x: f32, left: f32, width: f32) -> u8 {
    if width <= 0.0 {
        return 0;
    }
    ((x - left) / width * 100.0).round().clamp(0.0, 100.0) as u8
}

impl Slider {
    pub fn new(value: u8) -> Self {
        Self {
            value: value.min(100),
            bounds: Bounds::default(),
            dragging: false,
        }
    }

    pub fn value(&self) -> u8 {
        self.value
    }

    /// Follows a change made elsewhere, unless the user is dragging.
    pub fn set(&mut self, value: u8, cx: &mut Context<Self>) {
        if !self.dragging && self.value != value.min(100) {
            self.value = value.min(100);
            cx.notify();
        }
    }

    fn point_at(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let value = value_at(
            x.into(),
            self.bounds.origin.x.into(),
            self.bounds.size.width.into(),
        );
        if value != self.value {
            self.value = value;
            cx.emit(Moved(value));
            cx.notify();
        }
    }
}

impl Render for Slider {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let (track, thumb) = (theme.slider_track_height, theme.slider_thumb_size);
        let fraction = f32::from(self.value) / 100.0;
        let entity = cx.entity();

        let fill = div()
            .h_full()
            .w(relative(fraction))
            .rounded(track / 2.)
            .bg(theme.accent);
        let rail = div()
            .relative()
            .w_full()
            .h(track)
            .rounded(track / 2.)
            .bg(theme.separator)
            .child(fill)
            .child(
                div()
                    .absolute()
                    .top((track - thumb) / 2.)
                    .left(relative(fraction))
                    .ml(-thumb / 2.)
                    .size(thumb)
                    .rounded(thumb / 2.)
                    .bg(theme.accent),
            )
            .child(
                canvas(
                    move |bounds, _, cx| entity.update(cx, |this, _| this.bounds = bounds),
                    |_, _, _, _| (),
                )
                .absolute()
                .size_full(),
            );

        div()
            .w_full()
            .h(thumb)
            .flex()
            .items_center()
            .child(rail)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.dragging = true;
                    this.point_at(event.position.x, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                // The button may have been released outside the window.
                this.dragging &= event.pressed_button == Some(MouseButton::Left);
                if this.dragging {
                    this.point_at(event.position.x, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_maps_onto_the_track() {
        assert_eq!(value_at(10.0, 10.0, 200.0), 0);
        assert_eq!(value_at(110.0, 10.0, 200.0), 50);
        assert_eq!(value_at(500.0, 10.0, 200.0), 100);
        assert_eq!(value_at(0.0, 10.0, 200.0), 0);
        assert_eq!(value_at(5.0, 0.0, 0.0), 0);
    }
}
