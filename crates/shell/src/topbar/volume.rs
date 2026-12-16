//! The popup with the volume slider and the mute button.

use gpui::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div,
};
use platform::status::Volume;
use ui::Slider;

use super::status::SystemStatus;
use crate::popup;

/// How much an arrow key changes the volume.
pub const STEP: u8 = 2;

pub struct VolumeView {
    status: Entity<SystemStatus>,
    slider: Entity<Slider>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

/// Moving the slider also ends muting, as the system's own slider does.
pub fn change_volume(percent: u8, muted: bool) {
    platform::status::set_volume(percent);
    if muted && percent > 0 {
        platform::status::set_muted(false);
    }
}

fn volume_of(status: &Entity<SystemStatus>, cx: &gpui::App) -> Volume {
    status.read(cx).status.volume.unwrap_or(Volume {
        percent: 0,
        muted: false,
    })
}

impl VolumeView {
    pub fn new(status: Entity<SystemStatus>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let percent = volume_of(&status, cx).percent;
        let slider = cx.new(|_| Slider::new(percent));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let moved = cx.subscribe(&slider, |this, _, event: &ui::Moved, cx| {
            change_volume(event.0, volume_of(&this.status, cx).muted);
        });
        let changed = cx.observe(&status, |this, status, cx| {
            let percent = volume_of(&status, cx).percent;
            this.slider.update(cx, |slider, cx| slider.set(percent, cx));
            cx.notify();
        });
        let left =
            popup::on_deactivate(window, cx, |_, window, cx| crate::motion::leave(window, cx));
        Self {
            status,
            slider,
            focus,
            _subscriptions: [moved, changed, left],
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let volume = volume_of(&self.status, cx);
        match event.keystroke.key.as_str() {
            "escape" => crate::motion::leave(window, cx),
            "left" | "down" => change_volume(volume.percent.saturating_sub(STEP), volume.muted),
            "right" | "up" => change_volume((volume.percent + STEP).min(100), volume.muted),
            _ => {}
        }
    }
}

impl Render for VolumeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let volume = volume_of(&self.status, cx);
        let theme = cx.global::<ui::Theme>();
        let hover_bg = theme.hover_bg;

        let mute = div()
            .id("mute")
            .size(theme.menu_row_height)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_control)
            .hover(move |style| style.bg(hover_bg))
            .font_family(ui::ICON_FONT)
            .text_size(theme.topbar_icon_size)
            .child(ui::volume_glyph(volume.percent, volume.muted))
            .on_click(move |_, _, _| platform::status::set_muted(!volume.muted));

        div()
            .size_full()
            .flex()
            .items_center()
            .gap(theme.spacing * 3.)
            .px(theme.spacing * 3.)
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_button)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(mute)
            .child(div().flex_1().child(self.slider.clone()))
            .child(
                div()
                    .w(theme.spacing * 8.)
                    .flex_none()
                    .child(volume.percent.to_string()),
            )
    }
}
