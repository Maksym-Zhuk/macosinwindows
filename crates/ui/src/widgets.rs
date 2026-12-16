use gpui::{
    Context, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement, Pixels, Render,
    SharedString, Stateful, Styled, Window, div, px,
};

use crate::Theme;

/// The launcher button mark: three tiles and a dot in the accent colour.
pub fn launcher_glyph(theme: &Theme, size: Pixels) -> impl IntoElement {
    let gap = size / 10.;
    let tile = (size - gap) / 2.;
    let accent = theme.accent;
    let corner = theme.radius_control;
    let shape = move |radius: Pixels| div().size(tile).rounded(radius).bg(accent);
    let row = move || div().flex().gap(gap);

    div()
        .flex()
        .flex_col()
        .gap(gap)
        .child(row().child(shape(corner)).child(shape(tile / 2.)))
        .child(row().child(shape(corner)).child(shape(corner)))
}

/// Thin vertical divider between dock groups.
pub fn separator(theme: &Theme, height: Pixels) -> impl IntoElement {
    div().w(px(1.)).h(height).bg(theme.separator)
}

/// Thin horizontal divider between dock groups of a dock along a side.
pub fn separator_flat(theme: &Theme, width: Pixels) -> impl IntoElement {
    div().h(px(1.)).w(width).bg(theme.separator)
}

/// Label shown in its own small window above a dock item.
pub struct TooltipView {
    pub text: SharedString,
}

impl Render for TooltipView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_button)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .child(self.text.clone())
    }
}

/// A Fluent on/off switch; the caller handles the click.
pub fn toggle(theme: &Theme, id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    let knob = theme.switch_height - theme.spacing * 2.;
    let track = div()
        .id(id)
        .w(theme.switch_width)
        .h(theme.switch_height)
        .flex_none()
        .flex()
        .items_center()
        .px(theme.spacing)
        .rounded(theme.switch_height / 2.)
        .border_1();
    let thumb = div().size(knob).rounded(knob / 2.);
    if on {
        track
            .justify_end()
            .bg(theme.accent)
            .border_color(theme.accent)
            .child(thumb.bg(theme.on_accent))
    } else {
        track
            .justify_start()
            .border_color(theme.text_secondary)
            .child(thumb.bg(theme.text_secondary))
    }
}

/// A button with a label, filled with the accent when it is the chosen one.
pub fn choice(
    theme: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    chosen: bool,
) -> Stateful<Div> {
    let hover_bg = theme.hover_bg;
    let button = div()
        .id(id)
        .h(theme.menu_row_height)
        .px(theme.spacing * 3.)
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme.radius_control)
        .border_1()
        .border_color(theme.panel_border)
        .child(label.into());
    if chosen {
        button.bg(theme.accent).text_color(theme.on_accent)
    } else {
        button.hover(move |style| style.bg(hover_bg))
    }
}
