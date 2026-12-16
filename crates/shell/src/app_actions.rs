//! Hiding, showing and closing a program, for the top bar's menu and the
//! shortcuts.

use gpui::{App, Entity};
use platform::window_ops;
use platform::windows_tracker::{WindowId, WindowInfo};

use crate::desktop::Desktop;
use crate::programs::running_app;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppAction {
    Hide,
    HideOthers,
    ShowAll,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Minimize(WindowId),
    Restore(WindowId),
    Close(WindowId),
}

/// The steps of an action. `key` is the program's, and `hidden` collects the
/// windows the shell has minimized. "Hide others" and "show all" leave the
/// other desktops alone.
pub fn app_steps(
    action: AppAction,
    windows: &[WindowInfo],
    key: Option<&str>,
    hidden: &mut Vec<WindowId>,
) -> Vec<Step> {
    let of_program = |window: &WindowInfo| {
        running_app(&window.app).is_some_and(|(found, _)| Some(found.as_str()) == key)
    };
    match action {
        AppAction::Hide | AppAction::HideOthers => {
            let own = action == AppAction::Hide;
            let minimized: Vec<WindowId> = windows
                .iter()
                .filter(|window| !window.minimized && of_program(window) == own)
                .filter(|window| own || window.on_current_desktop)
                .map(|window| window.id)
                .collect();
            hidden.extend(minimized.iter().copied());
            minimized.into_iter().map(Step::Minimize).collect()
        }
        AppAction::ShowAll => {
            // The last hidden comes back first, ending with the front one.
            let mut steps = Vec::new();
            let mut elsewhere = Vec::new();
            for id in hidden.drain(..).rev() {
                let window = windows.iter().find(|window| window.id == id);
                match window {
                    Some(window) if !window.minimized => {}
                    Some(window) if window.on_current_desktop => steps.push(Step::Restore(id)),
                    Some(_) => elsewhere.push(id),
                    None => {}
                }
            }
            elsewhere.reverse();
            *hidden = elsewhere;
            steps
        }
        AppAction::Quit => windows
            .iter()
            .filter(|window| of_program(window))
            .map(|window| Step::Close(window.id))
            .collect(),
    }
}

/// Carries the action out on the windows.
pub fn perform(desktop: &Entity<Desktop>, action: AppAction, key: Option<&str>, cx: &mut App) {
    let steps = desktop.update(cx, |desktop, _| {
        app_steps(action, &desktop.snapshot.windows, key, &mut desktop.hidden)
    });
    for step in steps {
        match step {
            Step::Minimize(id) => window_ops::minimize(id),
            Step::Restore(id) => window_ops::restore(id),
            Step::Close(id) => window_ops::close(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use platform::identity::AppIdentity;

    use super::*;

    fn window(id: isize, exe: &str, minimized: bool) -> WindowInfo {
        WindowInfo {
            id: WindowId::from_raw(id),
            title: exe.into(),
            app: AppIdentity {
                aumid: None,
                exe: Some(PathBuf::from(exe)),
            },
            minimized,
            desktop: None,
            on_current_desktop: true,
        }
    }

    fn away(id: isize, exe: &str, minimized: bool) -> WindowInfo {
        WindowInfo {
            on_current_desktop: false,
            ..window(id, exe, minimized)
        }
    }

    fn id(raw: isize) -> WindowId {
        WindowId::from_raw(raw)
    }

    #[test]
    fn show_all_brings_back_only_what_was_hidden() {
        let windows = [
            window(1, "a", false),
            window(2, "a", true),
            window(3, "b", false),
        ];
        let mut hidden = Vec::new();
        let steps = app_steps(AppAction::Hide, &windows, Some("run:a"), &mut hidden);
        assert_eq!(steps, [Step::Minimize(id(1))]);

        let now = [
            window(1, "a", true),
            window(2, "a", true),
            window(3, "b", false),
        ];
        let steps = app_steps(AppAction::ShowAll, &now, None, &mut hidden);
        assert_eq!(steps, [Step::Restore(id(1))]);
        assert!(hidden.is_empty());
    }

    #[test]
    fn others_are_hidden_and_the_program_is_closed_alone() {
        let windows = [
            window(1, "a", false),
            window(2, "b", false),
            window(3, "c", false),
        ];
        let mut hidden = Vec::new();
        let steps = app_steps(AppAction::HideOthers, &windows, Some("run:a"), &mut hidden);
        assert_eq!(steps, [Step::Minimize(id(2)), Step::Minimize(id(3))]);
        let steps = app_steps(AppAction::Quit, &windows, Some("run:a"), &mut hidden);
        assert_eq!(steps, [Step::Close(id(1))]);
    }

    #[test]
    fn other_desktops_are_left_alone_except_for_quitting() {
        let windows = [
            window(1, "a", false),
            window(2, "b", false),
            away(3, "b", false),
            away(4, "a", false),
        ];
        let mut hidden = Vec::new();
        let steps = app_steps(AppAction::HideOthers, &windows, Some("run:a"), &mut hidden);
        assert_eq!(steps, [Step::Minimize(id(2))]);
        let steps = app_steps(AppAction::Quit, &windows, Some("run:a"), &mut hidden);
        assert_eq!(steps, [Step::Close(id(1)), Step::Close(id(4))]);

        // A hidden window of another desktop waits there.
        let now = [window(2, "b", true), away(4, "a", true)];
        let mut hidden = vec![id(4), id(2)];
        let steps = app_steps(AppAction::ShowAll, &now, None, &mut hidden);
        assert_eq!(steps, [Step::Restore(id(2))]);
        assert_eq!(hidden, [id(4)]);
    }
}
