//! What the top bar's menus offer. Pure logic.

use config::Config;
use platform::desktops::{self, DesktopId};
use platform::power;

use crate::app_actions::AppAction;
use crate::menu::{Row, item};
use crate::shortcuts::{Id, hint};
use crate::strings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAction {
    About,
    Settings,
    ShellSettings,
    TaskManager,
    Sleep,
    Lock,
    /// Opens the confirmation.
    Ask(power::Action),
    Confirm(power::Action),
    Cancel,
}

pub fn system_rows(config: &Config) -> Vec<Row<SystemAction>> {
    let key = |id| hint(config, id);
    vec![
        item(strings::get().about_pc, SystemAction::About).glyph(ui::glyph::INFO),
        item(strings::get().windows_settings, SystemAction::Settings).glyph(ui::glyph::SETTINGS),
        item(strings::get().shell_settings, SystemAction::ShellSettings)
            .glyph(ui::glyph::SLIDERS)
            .hint(key(Id::ShellSettings)),
        item(strings::get().task_manager, SystemAction::TaskManager).glyph(ui::glyph::TASKS),
        Row::Separator,
        item(strings::get().sleep, SystemAction::Sleep).glyph(ui::glyph::SLEEP),
        item(strings::get().lock, SystemAction::Lock).glyph(ui::glyph::LOCK),
        item(
            strings::get().restart,
            SystemAction::Ask(power::Action::Restart),
        )
        .glyph(ui::glyph::RESTART),
        item(
            strings::get().shut_down,
            SystemAction::Ask(power::Action::Shutdown),
        )
        .glyph(ui::glyph::POWER),
        item(
            strings::get().sign_out,
            SystemAction::Ask(power::Action::SignOut),
        )
        .glyph(ui::glyph::PERSON),
    ]
}

/// "Cancel" comes first, so that a second click in the same place is harmless.
pub fn confirm_rows(action: power::Action) -> Vec<Row<SystemAction>> {
    let label = match action {
        power::Action::Restart => strings::get().confirm_restart,
        power::Action::Shutdown => strings::get().confirm_shut_down,
        power::Action::SignOut => strings::get().confirm_sign_out,
    };
    vec![
        item(strings::get().cancel, SystemAction::Cancel).glyph(ui::glyph::CANCEL),
        Row::Separator,
        item(label, SystemAction::Confirm(action)).glyph(ui::glyph::POWER),
    ]
}

/// `program` is false on the desktop, `hidden` whether there are windows to
/// bring back.
pub fn app_rows(program: bool, hidden: bool, config: &Config) -> Vec<Row<AppAction>> {
    let mut rows = Vec::new();
    if program {
        rows.push(
            item(strings::get().hide, AppAction::Hide)
                .glyph(ui::glyph::MINIMIZE)
                .hint(hint(config, Id::HideApp)),
        );
        rows.push(item(strings::get().hide_others, AppAction::HideOthers).glyph(ui::glyph::VIEW));
    }
    if hidden {
        rows.push(item(strings::get().show_all, AppAction::ShowAll).glyph(ui::glyph::WINDOWS));
    }
    if program {
        rows.push(Row::Separator);
        rows.push(
            item(strings::get().quit, AppAction::Quit)
                .glyph(ui::glyph::CANCEL)
                .hint(hint(config, Id::CloseApp)),
        );
    }
    rows
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopAction {
    Switch(DesktopId),
    Create,
    Close(DesktopId),
}

/// The desktops, the current one checked, then adding and closing.
pub fn desktop_rows(state: &desktops::State, config: &Config) -> Vec<Row<DesktopAction>> {
    let mut rows: Vec<Row<DesktopAction>> = state
        .desktops
        .iter()
        .enumerate()
        .map(|(index, desktop)| Row::Choice {
            label: strings::desktop_name(index, &desktop.name).into(),
            action: DesktopAction::Switch(desktop.id),
            checked: index == state.current,
        })
        .collect();
    rows.push(Row::Separator);
    rows.push(
        item(strings::get().new_desktop, DesktopAction::Create)
            .glyph(ui::glyph::ADD)
            .hint(hint(config, Id::NewDesktop)),
    );
    if let Some(current) = state.desktops.get(state.current)
        && state.desktops.len() > 1
    {
        rows.push(
            item(
                strings::get().close_desktop,
                DesktopAction::Close(current.id),
            )
            .glyph(ui::glyph::CANCEL)
            .hint(hint(config, Id::CloseDesktop)),
        );
    }
    rows
}

#[cfg(test)]
mod tests {
    use platform::desktops::DesktopInfo;

    use super::*;

    #[test]
    fn every_action_that_ends_the_session_is_confirmed() {
        let rows = system_rows(&Config::default());
        let direct = rows.iter().any(|row| {
            matches!(
                row,
                Row::Item {
                    action: SystemAction::Confirm(_),
                    ..
                }
            )
        });
        assert!(!direct);
        for action in [
            power::Action::Restart,
            power::Action::Shutdown,
            power::Action::SignOut,
        ] {
            let rows = confirm_rows(action);
            assert!(matches!(
                rows.first(),
                Some(Row::Item {
                    action: SystemAction::Cancel,
                    ..
                })
            ));
            assert!(matches!(
                rows.last(),
                Some(Row::Item { action: SystemAction::Confirm(found), .. }) if *found == action
            ));
        }
    }

    #[test]
    fn the_desktop_menu_only_brings_windows_back() {
        let config = Config::default();
        assert!(app_rows(false, false, &config).is_empty());
        assert_eq!(app_rows(false, true, &config).len(), 1);
        assert_eq!(app_rows(true, false, &config).len(), 4);
    }

    #[test]
    fn the_menus_show_the_shortcuts_that_do_the_same() {
        let mut config = Config::default();
        let hint_of = |rows: &[Row<AppAction>], wanted: AppAction| {
            rows.iter().find_map(|row| match row {
                Row::Item { action, hint, .. } if *action == wanted => hint.clone(),
                _ => None,
            })
        };
        let rows = app_rows(true, false, &config);
        assert_eq!(hint_of(&rows, AppAction::Quit).as_deref(), Some("Win+Q"));
        assert_eq!(
            hint_of(&rows, AppAction::Hide).as_deref(),
            Some("Ctrl+Win+H")
        );
        // Turning the extended set off takes the new ones away.
        config.hotkeys.extended = false;
        let rows = app_rows(true, false, &config);
        assert_eq!(hint_of(&rows, AppAction::Quit), None);
    }

    #[test]
    fn the_current_desktop_is_checked_and_can_be_closed() {
        let desktop = |id, name: &str| DesktopInfo {
            id: DesktopId::from_raw(id),
            name: name.into(),
            wallpaper: None,
        };
        let state = desktops::State {
            desktops: vec![desktop(1, ""), desktop(2, "Робота")],
            current: 1,
        };
        let rows = desktop_rows(&state, &Config::default());
        assert!(matches!(&rows[0], Row::Choice { label, checked: false, .. } if label == "Стіл 1"));
        assert!(matches!(&rows[1], Row::Choice { label, checked: true, .. } if label == "Робота"));
        assert!(matches!(
            rows.last(),
            Some(Row::Item { action: DesktopAction::Close(id), .. })
                if *id == DesktopId::from_raw(2)
        ));
    }
}
