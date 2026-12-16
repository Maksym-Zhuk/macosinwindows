//! The list of all shortcuts, as a window in the middle of the screen.

use config::Config;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, FocusHandle, Global, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, point, px, size,
};

use crate::popup::{self, Way};
use crate::shortcuts::{self, Group};
use crate::strings;
use crate::surfaces::Resources;

/// The window, while it is open.
#[derive(Default)]
struct Open(Option<AnyWindowHandle>);

impl Global for Open {}

/// A group of the list: its name and the actions with their shortcuts.
struct Section {
    name: &'static str,
    rows: Vec<(&'static str, Vec<String>)>,
}

/// What the list shows now: the shortcuts that work, grouped.
fn sections(config: &Config) -> Vec<Section> {
    let text = strings::get();
    Group::ALL
        .into_iter()
        .filter_map(|group| {
            let rows: Vec<_> = shortcuts::ALL
                .iter()
                .filter(|def| def.group == group)
                .map(|def| {
                    (
                        shortcuts::label(def.id, text),
                        shortcuts::keys(config, def.id),
                    )
                })
                .filter(|(_, keys)| !keys.is_empty())
                .collect();
            (!rows.is_empty()).then(|| Section {
                name: group.name(text),
                rows,
            })
        })
        .collect()
}

/// Opens the list, or closes it.
pub fn toggle(cx: &mut App) {
    let open = cx.try_global::<Open>().and_then(|open| open.0);
    if let Some(window) = open
        && cx.windows().contains(&window)
        && !crate::motion::is_closing(window, cx)
    {
        popup::close(window, cx);
        return;
    }
    let Some(screen) = crate::screens::at_cursor(cx) else {
        return;
    };
    let theme = cx.global::<ui::Theme>();
    let sections = sections(&cx.global::<Resources>().config);
    let rows: usize = sections.iter().map(|section| section.rows.len()).sum();
    let width = theme.cheatsheet_width;
    let height = theme.quick_row_height * (1 + sections.len()) as f32
        + theme.menu_row_height * rows as f32
        + theme.spacing * 8.
        + px(2.);
    let height = height.min(screen.size.height - theme.spacing * 8.);
    let bounds = Bounds::new(
        point(
            screen.origin.x + (screen.size.width - width) / 2.,
            screen.origin.y + (screen.size.height - height) / 2.,
        ),
        size(width, height),
    );
    let opening = popup::open(bounds, screen, Way::Drop, SheetView::new, cx);
    cx.spawn(async move |cx| match opening.await {
        Ok(window) => cx.update(|cx| cx.set_global(Open(Some(window)))),
        Err(error) => tracing::warn!(%error, "cannot open the list of shortcuts"),
    })
    .detach();
}

struct SheetView {
    focus: FocusHandle,
    _activation: Subscription,
}

impl SheetView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let activation =
            popup::on_deactivate(window, cx, |_, window, cx| crate::motion::leave(window, cx));
        Self {
            focus,
            _activation: activation,
        }
    }
}

impl Render for SheetView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let theme = cx.global::<ui::Theme>().clone();
        let sections = sections(&cx.global::<Resources>().config);
        let parts: Vec<_> = sections
            .into_iter()
            .map(|section| {
                let rows: Vec<_> = section
                    .rows
                    .into_iter()
                    .map(|(name, keys)| {
                        let chips: Vec<_> = keys
                            .into_iter()
                            .map(|key| {
                                div()
                                    .px(theme.spacing * 2.)
                                    .rounded(theme.radius_control)
                                    .bg(theme.placeholder_bg)
                                    .child(key)
                            })
                            .collect();
                        div()
                            .h(theme.menu_row_height)
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(theme.spacing * 2.)
                            .child(name)
                            .child(div().flex().gap(theme.spacing).children(chips))
                    })
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(theme.quick_row_height)
                            .flex()
                            .items_center()
                            .px(theme.spacing * 2.)
                            .text_color(theme.text_secondary)
                            .child(section.name),
                    )
                    .children(rows)
            })
            .collect();
        div()
            .id("cheatsheet")
            .size_full()
            .flex()
            .flex_col()
            .p(theme.spacing * 4.)
            .bg(theme.flyout_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_panel)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .overflow_y_scroll()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    crate::motion::leave(window, cx);
                }
            }))
            .on_click(|_, window, cx| crate::motion::leave(window, cx))
            .child(
                div()
                    .h(theme.quick_row_height)
                    .flex()
                    .items_center()
                    .px(theme.spacing * 2.)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(strings::get().cheatsheet_title),
            )
            .children(parts)
    }
}

/// The height the list needs, for tests.
#[cfg(test)]
fn rows_of(config: &Config) -> usize {
    sections(config)
        .iter()
        .map(|section| section.rows.len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_shows_only_what_works() {
        let mut config = Config::default();
        let all = rows_of(&config);
        assert!(all > 8);
        // The theme, the microphone and staying awake have no key yet.
        assert!(
            sections(&config)
                .iter()
                .all(|section| section.rows.iter().all(|(_, keys)| !keys.is_empty()))
        );
        config.hotkeys.extended = false;
        assert_eq!(rows_of(&config), 8);
        config.hotkeys.search.clear();
        assert_eq!(rows_of(&config), 7);
    }
}
