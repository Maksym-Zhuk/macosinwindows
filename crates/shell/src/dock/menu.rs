//! What the context menus of the dock icons offer.

use std::path::PathBuf;

use config::AppTarget;
use platform::desktops::{self, DesktopId};
use platform::windows_tracker::{WindowId, WindowInfo};

use super::apps::Entry;
use crate::menu::{Row, item};
use crate::strings;

/// More windows than this are not listed one by one.
const LISTED_WINDOWS: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Focus(WindowId),
    NewWindow(AppTarget),
    /// Both name an entry by its key.
    Pin(String),
    Unpin(String),
    /// After the entry with this key.
    AddSeparator(String),
    RemoveSeparator(String),
    /// A program in a folder, by its key.
    RemoveFromFolder(String),
    OpenFolder(u32),
    Dissolve(u32),
    ShowLocation(PathBuf),
    Move(WindowId, DesktopId),
    /// All windows of the program that owns this one, side by side.
    ShowWindows(WindowId),
    Close(Vec<WindowId>),
    OpenBin,
    EmptyBin,
}

/// A desktop a window can be moved to.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveTarget {
    pub window: WindowId,
    pub desktop: DesktopId,
    pub name: String,
}

/// Every desktop but the one the window is on.
pub fn move_targets(window: &WindowInfo, desktops: &desktops::State) -> Vec<MoveTarget> {
    let current = desktops.desktops.get(desktops.current).map(|d| d.id);
    let own = window
        .desktop
        .or(current.filter(|_| window.on_current_desktop));
    desktops
        .desktops
        .iter()
        .enumerate()
        .filter(|(_, desktop)| Some(desktop.id) != own)
        .map(|(index, desktop)| MoveTarget {
            window: window.id,
            desktop: desktop.id,
            name: strings::desktop_name(index, &desktop.name),
        })
        .collect()
}

/// The menu of a program. `titles` lists its windows, most recent first.
pub fn app_rows(
    entry: &Entry,
    titles: &[(WindowId, String)],
    exe: Option<PathBuf>,
    moves: &[MoveTarget],
    in_folder: bool,
) -> Vec<Row<Action>> {
    let mut rows: Vec<Row<Action>> = titles
        .iter()
        .take(LISTED_WINDOWS)
        .map(|(id, title)| item(title.clone(), Action::Focus(*id)).glyph(ui::glyph::WINDOWS))
        .collect();
    if !rows.is_empty() {
        rows.push(Row::Separator);
    }

    let open = if entry.windows.is_empty() {
        strings::get().open
    } else {
        strings::get().new_window
    };
    rows.push(item(open, Action::NewWindow(entry.target.clone())).glyph(ui::glyph::OPEN));
    if let Some(&window) = entry.windows.first() {
        rows.push(
            item(strings::get().show_all_windows, Action::ShowWindows(window))
                .glyph(ui::glyph::WINDOWS),
        );
    }
    if in_folder {
        rows.push(
            item(
                strings::get().remove_from_folder,
                Action::RemoveFromFolder(entry.key.clone()),
            )
            .glyph(ui::glyph::UNPIN),
        );
    }
    rows.push(if entry.pinned {
        item(strings::get().unpin, Action::Unpin(entry.key.clone())).glyph(ui::glyph::UNPIN)
    } else {
        item(strings::get().pin, Action::Pin(entry.key.clone())).glyph(ui::glyph::PIN)
    });
    if entry.pinned && !in_folder {
        rows.push(
            item(
                strings::get().add_separator,
                Action::AddSeparator(entry.key.clone()),
            )
            .glyph(ui::glyph::ADD),
        );
    }
    if let Some(exe) = exe {
        rows.push(
            item(strings::get().show_location, Action::ShowLocation(exe)).glyph(ui::glyph::FOLDER),
        );
    }

    if !moves.is_empty() {
        rows.push(Row::Separator);
        rows.extend(moves.iter().map(|target| {
            let action = Action::Move(target.window, target.desktop);
            item(strings::move_to(&target.name), action).glyph(ui::glyph::SWITCH)
        }));
    }

    if !entry.windows.is_empty() {
        let label = if entry.windows.len() == 1 {
            strings::get().close_window
        } else {
            strings::get().close_all
        };
        rows.push(Row::Separator);
        rows.push(item(label, Action::Close(entry.windows.clone())).glyph(ui::glyph::CANCEL));
    }
    rows
}

/// The menu of a folder.
pub fn folder_rows(id: u32) -> Vec<Row<Action>> {
    vec![
        item(strings::get().open, Action::OpenFolder(id)).glyph(ui::glyph::OPEN),
        item(strings::get().dissolve_folder, Action::Dissolve(id)).glyph(ui::glyph::DELETE),
    ]
}

/// The menu of a line the user put in.
pub fn separator_rows(key: &str) -> Vec<Row<Action>> {
    vec![
        item(
            strings::get().remove_separator,
            Action::RemoveSeparator(key.to_owned()),
        )
        .glyph(ui::glyph::DELETE),
    ]
}

pub fn bin_rows(empty: bool) -> Vec<Row<Action>> {
    let mut rows = vec![item(strings::get().open, Action::OpenBin).glyph(ui::glyph::OPEN)];
    if !empty {
        rows.push(item(strings::get().empty_bin, Action::EmptyBin).glyph(ui::glyph::DELETE));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(pinned: bool, windows: &[isize]) -> Entry {
        Entry {
            key: "k".into(),
            target: AppTarget::Uri { uri: "u:".into() },
            pinned,
            windows: windows.iter().copied().map(WindowId::from_raw).collect(),
            kind: super::super::apps::Kind::App,
        }
    }

    fn labels(rows: &[Row<Action>]) -> Vec<&str> {
        rows.iter()
            .map(|row| match row {
                Row::Item { label, .. } | Row::Choice { label, .. } => label.as_ref(),
                Row::Separator => "-",
            })
            .collect()
    }

    #[test]
    fn an_idle_pinned_program_can_be_opened_or_unpinned() {
        assert_eq!(
            labels(&app_rows(&entry(true, &[]), &[], None, &[], false)),
            [
                strings::get().open,
                strings::get().unpin,
                strings::get().add_separator
            ]
        );
    }

    #[test]
    fn a_running_program_lists_its_windows_first() {
        let titles = [
            (WindowId::from_raw(1), "one".to_owned()),
            (WindowId::from_raw(2), "two".to_owned()),
        ];
        let rows = app_rows(
            &entry(false, &[1, 2]),
            &titles,
            Some("a.exe".into()),
            &[],
            false,
        );
        assert_eq!(
            labels(&rows),
            [
                "one",
                "two",
                "-",
                strings::get().new_window,
                strings::get().show_all_windows,
                strings::get().pin,
                strings::get().show_location,
                "-",
                strings::get().close_all
            ]
        );
    }

    #[test]
    fn an_empty_bin_cannot_be_emptied() {
        assert_eq!(labels(&bin_rows(true)), [strings::get().open]);
        assert_eq!(bin_rows(false).len(), 2);
    }

    #[test]
    fn a_window_can_move_to_every_other_desktop() {
        let id = DesktopId::from_raw;
        let state = desktops::State {
            desktops: [1, 2, 3]
                .map(|raw| desktops::DesktopInfo {
                    id: id(raw),
                    name: String::new(),
                    wallpaper: None,
                })
                .to_vec(),
            current: 0,
        };
        let window = |desktop, on_current_desktop| WindowInfo {
            id: WindowId::from_raw(1),
            title: String::new(),
            app: Default::default(),
            minimized: false,
            desktop,
            on_current_desktop,
        };
        let targets = |window: WindowInfo| -> Vec<DesktopId> {
            move_targets(&window, &state)
                .into_iter()
                .map(|target| target.desktop)
                .collect()
        };
        assert_eq!(targets(window(Some(id(2)), false)), [id(1), id(3)]);
        // Its desktop is unknown, but it is on screen.
        assert_eq!(targets(window(None, true)), [id(2), id(3)]);
    }
}
