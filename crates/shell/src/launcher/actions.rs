//! What the context menu of a program in the launcher offers.

use std::path::PathBuf;

use config::AppTarget;
use platform::identity::AppIdentity;

use crate::menu::{Row, item};
use crate::strings;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Open(AppTarget),
    PinDock(AppTarget, AppIdentity),
    /// Names a dock icon by its key.
    UnpinDock(String),
    PinLauncher(AppTarget),
    UnpinLauncher(AppTarget),
    ShowLocation(PathBuf),
    RunAsAdmin(AppTarget),
}

pub struct Program {
    pub target: AppTarget,
    pub identity: AppIdentity,
    /// The key of the dock icon that already stands for it.
    pub dock_key: Option<String>,
    pub in_launcher: bool,
}

pub fn rows(program: Program) -> Vec<Row<Action>> {
    let Program {
        target,
        identity,
        dock_key,
        in_launcher,
    } = program;
    // Only desktop programs have a file to show or to elevate.
    let desktop = matches!(target, AppTarget::Path { .. });
    let location = identity.exe.clone().filter(|_| desktop);

    let mut rows =
        vec![item(strings::get().open, Action::Open(target.clone())).glyph(ui::glyph::OPEN)];
    rows.push(match dock_key {
        Some(key) => item(strings::get().unpin, Action::UnpinDock(key)).glyph(ui::glyph::UNPIN),
        None => item(
            strings::get().pin,
            Action::PinDock(target.clone(), identity),
        )
        .glyph(ui::glyph::PIN),
    });
    rows.push(if in_launcher {
        item(
            strings::get().unpin_from_launcher,
            Action::UnpinLauncher(target.clone()),
        )
        .glyph(ui::glyph::UNPIN)
    } else {
        item(
            strings::get().pin_to_launcher,
            Action::PinLauncher(target.clone()),
        )
        .glyph(ui::glyph::PIN)
    });
    if desktop {
        rows.push(Row::Separator);
        if let Some(exe) = location {
            rows.push(
                item(strings::get().show_location, Action::ShowLocation(exe))
                    .glyph(ui::glyph::FOLDER),
            );
        }
        rows.push(
            item(strings::get().run_as_admin, Action::RunAsAdmin(target)).glyph(ui::glyph::SHIELD),
        );
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(rows: &[Row<Action>]) -> Vec<&str> {
        rows.iter()
            .map(|row| match row {
                Row::Item { label, .. } | Row::Choice { label, .. } => label.as_ref(),
                Row::Separator => "-",
            })
            .collect()
    }

    #[test]
    fn a_desktop_program_can_be_shown_and_elevated() {
        let program = Program {
            target: AppTarget::Path {
                path: "a.lnk".into(),
            },
            identity: AppIdentity {
                aumid: None,
                exe: Some("a.exe".into()),
            },
            dock_key: None,
            in_launcher: false,
        };
        assert_eq!(
            labels(&rows(program)),
            [
                strings::get().open,
                strings::get().pin,
                strings::get().pin_to_launcher,
                "-",
                strings::get().show_location,
                strings::get().run_as_admin
            ]
        );
    }

    #[test]
    fn a_pinned_store_program_can_only_be_opened_or_unpinned() {
        let program = Program {
            target: AppTarget::Aumid { id: "x!y".into() },
            identity: AppIdentity::default(),
            dock_key: Some("pin:x".into()),
            in_launcher: true,
        };
        assert_eq!(
            labels(&rows(program)),
            [
                strings::get().open,
                strings::get().unpin,
                strings::get().unpin_from_launcher
            ]
        );
    }
}
