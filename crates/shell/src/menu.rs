//! A context menu in a small popup, shared by the dock, the launcher and the
//! top bar.

use gpui::{
    AnyWindowHandle, App, Bounds, Context, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div, px,
};

use crate::popup;
pub use crate::popup::{Placement, close};

#[derive(Debug, Clone, PartialEq)]
pub enum Row<A> {
    Item {
        label: SharedString,
        action: A,
        /// A glyph of the icon font shown before the label.
        glyph: Option<&'static str>,
        /// What is shown at the end of the row: a shortcut.
        hint: Option<SharedString>,
    },
    /// One of a set; the current one carries a check mark.
    Choice {
        label: SharedString,
        action: A,
        checked: bool,
    },
    Separator,
}

pub fn item<A>(label: impl Into<SharedString>, action: A) -> Row<A> {
    Row::Item {
        label: label.into(),
        action,
        glyph: None,
        hint: None,
    }
}

impl<A> Row<A> {
    /// Shows a shortcut at the end of an item.
    pub fn hint(mut self, text: Option<String>) -> Self {
        if let Row::Item { hint, .. } = &mut self {
            *hint = text.map(Into::into);
        }
        self
    }

    /// Puts an icon before the label of an item.
    pub fn glyph(mut self, icon: &'static str) -> Self {
        if let Row::Item { glyph, .. } = &mut self {
            *glyph = Some(icon);
        }
        self
    }
}

/// Why the menu closed by itself.
pub enum Closed<A> {
    Picked(A),
    Escaped,
    /// The focus moved to another window.
    Deactivated,
}

type OnClose<A> = Box<dyn FnOnce(Closed<A>, &mut App)>;

fn menu_height<A>(rows: &[Row<A>], theme: &ui::Theme) -> Pixels {
    let rows: Pixels = rows
        .iter()
        .map(|row| match row {
            Row::Item { .. } | Row::Choice { .. } => theme.menu_row_height,
            Row::Separator => theme.menu_separator_height,
        })
        .fold(px(0.), |total, height| total + height);
    rows + theme.menu_padding * 2.
}

/// Opens the menu, kept inside `screen`. `on_close` is not called when the
/// caller removes the window with [`close`]. The task must be awaited, never
/// blocked on.
pub fn open<A: Clone + 'static>(
    rows: Vec<Row<A>>,
    placement: Placement,
    screen: Bounds<Pixels>,
    on_close: impl FnOnce(Closed<A>, &mut App) + 'static,
    cx: &mut App,
) -> Task<anyhow::Result<AnyWindowHandle>> {
    let theme = cx.global::<ui::Theme>();
    let height = menu_height(&rows, theme);
    let bounds = popup::bounds(placement, theme.menu_width, height, theme.menu_gap, screen);
    let on_close: OnClose<A> = Box::new(on_close);
    popup::open(
        bounds,
        screen,
        placement.way(),
        move |window, cx| MenuView::new(rows, on_close, window, cx),
        cx,
    )
}

struct MenuView<A> {
    rows: Vec<Row<A>>,
    on_close: Option<OnClose<A>>,
    focus: FocusHandle,
    _activation: Subscription,
}

impl<A: Clone + 'static> MenuView<A> {
    fn new(
        rows: Vec<Row<A>>,
        on_close: OnClose<A>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let activation = popup::on_deactivate(window, cx, |this: &mut Self, window, cx| {
            this.finish(Closed::Deactivated, window, cx);
        });
        Self {
            rows,
            on_close: Some(on_close),
            focus,
            _activation: activation,
        }
    }

    fn finish(&mut self, reason: Closed<A>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(on_close) = self.on_close.take() {
            crate::motion::leave(window, cx);
            cx.defer(move |cx| on_close(reason, cx));
        }
    }
}

impl<A: Clone + 'static> Render for MenuView<A> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let theme = cx.global::<ui::Theme>();
        // A menu with choices or icons keeps room for them on every row, so
        // that the labels stand in one line.
        let choices = self
            .rows
            .iter()
            .any(|row| matches!(row, Row::Choice { .. } | Row::Item { glyph: Some(_), .. }));
        let rows = self.rows.iter().enumerate().map(|(index, row)| {
            let mut shortcut: Option<SharedString> = None;
            let (label, action, checked, icon) = match row {
                Row::Separator => {
                    return div()
                        .h(theme.menu_separator_height)
                        .flex()
                        .items_center()
                        .child(div().h(px(1.)).w_full().bg(theme.separator))
                        .into_any_element();
                }
                Row::Item {
                    label,
                    action,
                    glyph,
                    hint,
                } => {
                    shortcut = hint.clone();
                    (label, action, false, *glyph)
                }
                Row::Choice {
                    label,
                    action,
                    checked,
                } => (label, action, *checked, None),
            };
            let action = action.clone();
            let hover_bg = theme.hover_bg;
            let mark = choices.then(|| {
                div()
                    .w(theme.spacing * 5.)
                    .flex_none()
                    .font_family(ui::ICON_FONT)
                    .children(if checked {
                        Some(ui::glyph::CHECK)
                    } else {
                        icon
                    })
            });
            div()
                .id(index)
                .h(theme.menu_row_height)
                .flex()
                .items_center()
                .px(theme.spacing * 2.)
                .rounded(theme.radius_control)
                .hover(move |style| style.bg(hover_bg))
                .children(mark)
                .child(div().w_full().truncate().child(label.clone()))
                .children(shortcut.map(|text| {
                    div()
                        .flex_none()
                        .pl(theme.spacing * 4.)
                        .text_color(theme.text_secondary)
                        .child(text)
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.finish(Closed::Picked(action.clone()), window, cx);
                }))
                .into_any_element()
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .p(theme.menu_padding)
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_button)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.finish(Closed::Escaped, window, cx);
                }
            }))
            .children(rows)
    }
}
