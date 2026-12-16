//! Ending the active program by force, after asking.

use gpui::{App, Bounds, point, px};
use platform::windows_tracker::WindowId;

use crate::menu::{self, Closed, Placement, Row, item};
use crate::programs::{active_program, running_app};
use crate::strings;
use crate::surfaces::Resources;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Cancel,
    End,
}

/// The rows of the question: "Cancel" comes first, so that a second press in
/// the same place is harmless.
fn rows(name: &str) -> Vec<Row<Choice>> {
    vec![
        item(strings::get().cancel, Choice::Cancel).glyph(ui::glyph::CANCEL),
        Row::Separator,
        item(strings::end_program(name), Choice::End).glyph(ui::glyph::POWER),
    ]
}

/// Asks whether to end the program in front, and ends it if the answer is yes.
pub fn ask(cx: &mut App) {
    let desktop = cx.global::<Resources>().desktop.clone();
    let snapshot = desktop.read(cx).snapshot.clone();
    let Some((key, target)) = active_program(&snapshot) else {
        return;
    };
    let windows: Vec<WindowId> = snapshot
        .windows
        .iter()
        .filter(|window| running_app(&window.app).is_some_and(|(found, _)| found == key))
        .map(|window| window.id)
        .collect();
    if windows.is_empty() {
        return;
    }
    cx.spawn(async move |cx| {
        let name = cx
            .background_executor()
            .spawn(async move { platform::icons::display_name(&target) })
            .await
            .unwrap_or(key);
        let opening = cx.update(|cx| {
            let screen: Bounds<gpui::Pixels> = crate::screens::at_cursor(cx).unwrap_or_default();
            let width = cx.global::<ui::Theme>().menu_width;
            let at = point(
                screen.origin.x + (screen.size.width - width) / 2.,
                screen.origin.y + screen.size.height / 3. - px(40.),
            );
            let on_close = move |closed, cx: &mut App| {
                if let Closed::Picked(Choice::End) = closed {
                    cx.background_executor()
                        .spawn(async move {
                            for window in windows {
                                platform::window_ops::terminate(window);
                            }
                        })
                        .detach();
                }
            };
            menu::open(rows(&name), Placement::At(at), screen, on_close, cx)
        });
        if let Err(error) = opening.await {
            tracing::warn!(%error, "cannot ask about ending a program");
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_starts_with_cancelling() {
        let rows = rows("Notepad");
        assert!(matches!(
            rows.first(),
            Some(Row::Item {
                action: Choice::Cancel,
                ..
            })
        ));
        assert!(matches!(
            rows.last(),
            Some(Row::Item {
                action: Choice::End,
                ..
            })
        ));
    }
}
