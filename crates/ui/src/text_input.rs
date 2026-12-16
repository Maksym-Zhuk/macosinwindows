//! A one-line text field whose caret stays at the end: enough for search boxes,
//! which leave the arrow keys to the list below them.
//!
//! Text arrives through GPUI's input handler, so keyboard layouts and input
//! methods work. Editing keys are handled here and stop propagating; all other
//! keys reach the parent.

use std::ops::Range;

use gpui::{
    Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render,
    SharedString, Styled as _, UTF16Selection, Window, canvas, div, px,
};

use crate::Theme;

/// The text changed.
pub struct Changed;

pub struct TextInput {
    focus: FocusHandle,
    text: String,
    placeholder: SharedString,
    /// The whole text is selected, so the next edit replaces it.
    selected: bool,
    /// Byte offset where an input method's unconfirmed text starts.
    composing_from: Option<usize>,
    /// Shows a dot for every character, for passwords.
    masked: bool,
}

impl EventEmitter<Changed> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            placeholder: placeholder.into(),
            selected: false,
            composing_from: None,
            masked: false,
        }
    }

    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    /// Puts text into the field without reporting a change.
    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.selected = false;
        self.composing_from = None;
        self.text = text.into();
        cx.notify();
    }

    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        self.masked = masked;
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.selected = false;
        self.composing_from = None;
        if !self.text.is_empty() {
            self.text.clear();
            self.changed(cx);
        }
        cx.notify();
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(Changed);
        cx.notify();
    }

    /// Replaces the text from `start`, or everything if it is selected.
    fn replace_from(&mut self, start: usize, new: &str, cx: &mut Context<Self>) {
        let start = if self.selected { 0 } else { start };
        self.selected = false;
        self.text.truncate(start);
        self.text
            .extend(new.chars().filter(|character| !character.is_control()));
        self.changed(cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let control = keystroke.modifiers.control;
        match keystroke.key.as_str() {
            "backspace" => {
                let keep = if self.selected {
                    0
                } else if control {
                    previous_word(&self.text)
                } else {
                    self.text
                        .char_indices()
                        .next_back()
                        .map_or(0, |(index, _)| index)
                };
                self.replace_from(keep, "", cx);
            }
            "a" if control => {
                self.selected = !self.text.is_empty();
                cx.notify();
            }
            "v" if control => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace_from(self.text.len(), &text.replace(['\r', '\n'], " "), cx);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn utf16_len(&self) -> usize {
        self.text.encode_utf16().count()
    }

    fn byte_offset(&self, utf16: usize) -> usize {
        let mut seen = 0;
        for (index, character) in self.text.char_indices() {
            if seen >= utf16 {
                return index;
            }
            seen += character.len_utf16();
        }
        self.text.len()
    }
}

/// Where the last word, with the spaces after it, starts.
fn previous_word(text: &str) -> usize {
    text.trim_end()
        .rfind(char::is_whitespace)
        .map_or(0, |index| {
            index + text[index..].chars().next().map_or(0, char::len_utf8)
        })
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.byte_offset(range.start)..self.byte_offset(range.end);
        self.text.get(range).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.utf16_len();
        Some(UTF16Selection {
            range: if self.selected { 0..end } else { end..end },
            reversed: false,
        })
    }

    fn set_selected_text_range(&mut self, _: Range<usize>, _: &mut Window, _: &mut Context<Self>) {}

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.utf16_len())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let start = self.composing_from?;
        Some(self.text[..start].encode_utf16().count()..self.utf16_len())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing_from = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = range
            .map(|range| self.byte_offset(range.start))
            .or(self.composing_from)
            .unwrap_or(self.text.len());
        self.composing_from = None;
        self.replace_from(start, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = range
            .map(|range| self.byte_offset(range.start))
            .or(self.composing_from)
            .unwrap_or(if self.selected { 0 } else { self.text.len() });
        self.composing_from = (!text.is_empty()).then_some(start);
        self.replace_from(start, text, cx);
    }

    /// Where an input method puts its candidate window: under the field.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.utf16_len())
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        // Only the field the keyboard is in shows a caret.
        let caret = div().w(px(1.)).h(theme.search_text_size * 1.25);
        let caret = if self.focus.is_focused(window) {
            caret.bg(theme.accent)
        } else {
            caret
        };
        let text = if self.text.is_empty() {
            div().flex().items_center().gap(px(1.)).child(caret).child(
                div()
                    .text_color(theme.text_secondary)
                    .child(self.placeholder.clone()),
            )
        } else {
            let selection = theme.accent.opacity(0.4);
            let shown = if self.masked {
                "\u{2022}".repeat(self.text.chars().count())
            } else {
                self.text.clone()
            };
            let shown = div().child(SharedString::from(shown));
            div()
                .flex()
                .items_center()
                .gap(px(1.))
                .child(if self.selected {
                    shown.bg(selection)
                } else {
                    shown
                })
                .child(caret)
        };

        let entity = cx.entity();
        let focus = self.focus.clone();
        div()
            .id("text-input")
            .relative()
            .size_full()
            .flex()
            .items_center()
            .overflow_hidden()
            .px(theme.spacing * 3.)
            .rounded(theme.radius_button)
            .bg(theme.field_bg)
            .border_1()
            .border_color(theme.panel_border)
            .text_size(theme.search_text_size)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(text)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, entity.clone()),
                            cx,
                        );
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_word_keeps_the_space_before_it() {
        assert_eq!(previous_word("visual studio"), 7);
        assert_eq!(previous_word("visual studio "), 7);
        assert_eq!(previous_word("word"), 0);
        assert_eq!(previous_word(""), 0);
    }
}
