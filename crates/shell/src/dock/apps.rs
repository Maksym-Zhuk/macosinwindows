//! Which programs the dock shows and what a click on one of them does. Pure
//! logic: no Windows calls and no GPUI.

use std::collections::HashSet;

use config::{AppTarget, ClickActive, ClickMany, DockFolder, DockItem, PinnedApp};
use platform::desktops::DesktopId;
use platform::identity::AppIdentity;
use platform::windows_tracker::{Snapshot, WindowId, WindowInfo};

use crate::programs::running_app;

#[derive(Debug, Clone)]
pub struct Pinned {
    pub target: AppTarget,
    pub identity: AppIdentity,
    /// Overrides the name reported by the system.
    pub name: Option<String>,
}

pub fn pin_key(target: &AppTarget) -> String {
    format!("pin:{target:?}")
}

/// Programs grouped under one icon.
#[derive(Debug, Clone)]
pub struct Folder {
    /// Stable while the shell runs; the file does not keep it.
    pub id: u32,
    pub name: String,
    pub apps: Vec<Pinned>,
}

/// What the user keeps in the dock, in order.
#[derive(Debug, Clone)]
pub enum Pin {
    App(Pinned),
    /// A line between groups; the number tells them apart.
    Separator(u32),
    Folder(Folder),
}

impl Pin {
    /// The key of the entry that shows it.
    pub fn key(&self) -> String {
        match self {
            Pin::App(app) => pin_key(&app.target),
            Pin::Separator(id) => format!("sep:{id}"),
            Pin::Folder(folder) => format!("folder:{}", folder.id),
        }
    }

    /// Every program in it.
    pub fn programs(&self) -> Vec<&Pinned> {
        match self {
            Pin::App(app) => vec![app],
            Pin::Separator(_) => Vec::new(),
            Pin::Folder(folder) => folder.apps.iter().collect(),
        }
    }
}

/// Makes pins of what the config keeps, numbering separators and folders.
pub fn pins_of(items: &[DockItem]) -> Vec<Pin> {
    let pinned = |app: &PinnedApp| Pinned {
        target: app.target.clone(),
        identity: Default::default(),
        name: app.name.clone(),
    };
    items
        .iter()
        .enumerate()
        .map(|(id, item)| match item {
            DockItem::App(app) => Pin::App(pinned(app)),
            DockItem::Separator => Pin::Separator(id as u32),
            DockItem::Folder(folder) => Pin::Folder(Folder {
                id: id as u32,
                name: folder.name.clone(),
                apps: folder.apps.iter().map(pinned).collect(),
            }),
        })
        .collect()
}

/// What the config keeps of the pins.
pub fn items_of(pins: &[Pin]) -> Vec<DockItem> {
    let app = |pinned: &Pinned| PinnedApp {
        name: pinned.name.clone(),
        target: pinned.target.clone(),
    };
    pins.iter()
        .map(|pin| match pin {
            Pin::App(pinned) => DockItem::App(app(pinned)),
            Pin::Separator(_) => DockItem::Separator,
            Pin::Folder(folder) => DockItem::Folder(DockFolder {
                name: folder.name.clone(),
                apps: folder.apps.iter().map(app).collect(),
            }),
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    App,
    Folder,
    Separator,
}

/// One icon in the dock.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Stable for as long as the icon exists.
    pub key: String,
    /// What to start for a new instance, and whose icon to show.
    pub target: AppTarget,
    pub pinned: bool,
    /// Most recently activated first.
    pub windows: Vec<WindowId>,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Running,
    Active,
    Attention,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Launch,
    Focus(WindowId),
    Minimize(WindowId),
    /// Go to another desktop and focus the window there.
    Switch(DesktopId, WindowId),
    /// All windows of the program that owns this one, side by side.
    Windows(WindowId),
    /// The settings say a click on the active program does nothing.
    Nothing,
}

/// What the settings make of a click on the program that is active.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Behavior {
    /// It has one window.
    pub single: ClickActive,
    /// It has several.
    pub several: ClickMany,
}

/// Pinned things in their order, then the other running programs in the order
/// they appeared (`previous` is the last result).
pub fn merge(pins: &[Pin], previous: &[Entry], windows: &[WindowInfo]) -> Vec<Entry> {
    // The programs that windows can belong to, and the entry each one is shown by.
    let mut pinned: Vec<Pinned> = Vec::new();
    let mut owner: Vec<usize> = Vec::new();
    let nothing = || AppTarget::Uri { uri: String::new() };
    let mut entries: Vec<Entry> = Vec::new();
    for pin in pins {
        for app in pin.programs() {
            pinned.push(app.clone());
            owner.push(entries.len());
        }
        let (kind, target) = match pin {
            Pin::App(app) => (Kind::App, app.target.clone()),
            Pin::Separator(_) => (Kind::Separator, nothing()),
            Pin::Folder(folder) => (
                Kind::Folder,
                folder
                    .apps
                    .first()
                    .map_or_else(nothing, |a| a.target.clone()),
            ),
        };
        entries.push(Entry {
            key: pin.key(),
            target,
            pinned: true,
            windows: Vec::new(),
            kind,
        });
    }
    entries.extend(
        previous
            .iter()
            .filter(|entry| !entry.pinned)
            .map(|entry| Entry {
                windows: Vec::new(),
                ..entry.clone()
            }),
    );
    let mut known: HashSet<String> = entries.iter().map(|entry| entry.key.clone()).collect();

    for window in windows {
        if let Some(index) = pinned_index(&pinned, &window.app) {
            entries[owner[index]].windows.push(window.id);
            continue;
        }
        let Some((key, target)) = running_app(&window.app) else {
            continue;
        };
        if known.insert(key.clone()) {
            entries.push(Entry {
                key,
                target,
                pinned: false,
                windows: vec![window.id],
                kind: Kind::App,
            });
        } else if let Some(entry) = entries.iter_mut().find(|entry| entry.key == key) {
            entry.windows.push(window.id);
        }
    }

    entries.retain(|entry| entry.pinned || !entry.windows.is_empty());
    entries
}

/// A match by `AppUserModelID` wins. The executable only counts when one side
/// has no ID, so that e.g. a browser's installed web app stays separate.
fn pinned_index(pinned: &[Pinned], app: &AppIdentity) -> Option<usize> {
    let by_aumid = app.aumid.as_ref().and_then(|aumid| {
        pinned
            .iter()
            .position(|pinned| pinned.identity.aumid.as_ref() == Some(aumid))
    });
    by_aumid.or_else(|| {
        let exe = app.exe.as_ref()?;
        pinned.iter().position(|pinned| {
            pinned.identity.exe.as_ref() == Some(exe)
                && (pinned.identity.aumid.is_none() || app.aumid.is_none())
        })
    })
}

/// Whether the pinned entry already stands for this program, which may be given
/// by another shortcut than the pinned one.
pub fn same_program(pinned: &Pinned, target: &AppTarget, identity: &AppIdentity) -> bool {
    pinned.target == *target || pinned_index(std::slice::from_ref(pinned), identity).is_some()
}

/// The windows of a program, most recent first.
pub fn windows_of(snapshot: &Snapshot, app: &Pinned) -> Vec<WindowId> {
    snapshot
        .windows
        .iter()
        .filter(|window| pinned_index(std::slice::from_ref(app), &window.app).is_some())
        .map(|window| window.id)
        .collect()
}

pub fn state(entry: &Entry, snapshot: &Snapshot) -> State {
    if entry
        .windows
        .iter()
        .any(|id| snapshot.attention.contains(id))
    {
        State::Attention
    } else if snapshot
        .foreground
        .is_some_and(|id| entry.windows.contains(&id))
    {
        State::Active
    } else if entry.windows.is_empty() {
        State::Idle
    } else {
        State::Running
    }
}

/// The desktop of a window that is not on the current one.
fn elsewhere(snapshot: &Snapshot, id: WindowId) -> Option<DesktopId> {
    let window = snapshot.windows.iter().find(|window| window.id == id)?;
    window.desktop.filter(|_| !window.on_current_desktop)
}

/// Focuses the window, going to its desktop first if needed.
pub fn go_to(snapshot: &Snapshot, id: WindowId) -> Click {
    match elsewhere(snapshot, id) {
        Some(desktop) => Click::Switch(desktop, id),
        None => Click::Focus(id),
    }
}

/// `SPEC.md` §3.3: launch, focus, minimise the only window, or cycle. Windows
/// of the current desktop come first; without any, the click goes to the
/// desktop of the most recent one.
pub fn click(entry: &Entry, snapshot: &Snapshot, behavior: Behavior) -> Click {
    let Some(&recent) = entry.windows.first() else {
        return Click::Launch;
    };
    if let Some(&attention) = entry
        .windows
        .iter()
        .find(|id| snapshot.attention.contains(id))
    {
        return go_to(snapshot, attention);
    }
    let here: Vec<WindowId> = entry
        .windows
        .iter()
        .copied()
        .filter(|&id| elsewhere(snapshot, id).is_none())
        .collect();
    let (Some(&front), Some(&back)) = (here.first(), here.last()) else {
        return go_to(snapshot, recent);
    };
    match snapshot.foreground {
        Some(active) if here.contains(&active) => {
            if here.len() == 1 {
                match behavior.single {
                    ClickActive::Minimize => Click::Minimize(active),
                    ClickActive::Nothing => Click::Nothing,
                }
            } else {
                match behavior.several {
                    // The order is by last activation, so this visits every window.
                    ClickMany::Cycle => Click::Focus(back),
                    ClickMany::Windows => Click::Windows(active),
                }
            }
        }
        _ => Click::Focus(front),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn identity(aumid: Option<&str>, exe: Option<&str>) -> AppIdentity {
        AppIdentity {
            aumid: aumid.map(Into::into),
            exe: exe.map(PathBuf::from),
        }
    }

    fn pin(name: &str, app: AppIdentity) -> Pin {
        Pin::App(Pinned {
            target: AppTarget::Uri { uri: name.into() },
            identity: app,
            name: None,
        })
    }

    fn window(id: isize, app: AppIdentity) -> WindowInfo {
        WindowInfo {
            id: WindowId::from_raw(id),
            title: String::new(),
            app,
            minimized: false,
            desktop: None,
            on_current_desktop: true,
        }
    }

    fn ids(raw: &[isize]) -> Vec<WindowId> {
        raw.iter().copied().map(WindowId::from_raw).collect()
    }

    fn entry(windows: &[isize]) -> Entry {
        Entry {
            key: "k".into(),
            target: AppTarget::Uri { uri: "u:".into() },
            pinned: true,
            windows: ids(windows),
            kind: Kind::App,
        }
    }

    fn snapshot(foreground: Option<isize>) -> Snapshot {
        Snapshot {
            foreground: foreground.map(WindowId::from_raw),
            ..Default::default()
        }
    }

    #[test]
    fn windows_join_their_pinned_program() {
        let pinned = [
            pin("a", identity(Some("vendor.a"), Some("a.exe"))),
            pin("b", identity(None, Some("b.exe"))),
        ];
        let windows = [
            window(1, identity(None, Some("a.exe"))),
            window(2, identity(Some("vendor.a"), Some("other.exe"))),
            window(3, identity(Some("b.own.id"), Some("b.exe"))),
        ];
        let entries = merge(&pinned, &[], &windows);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].windows, ids(&[1, 2]));
        assert_eq!(entries[1].windows, ids(&[3]));
    }

    #[test]
    fn windows_of_a_program_in_a_folder_show_on_the_folder() {
        let inside = Pinned {
            target: AppTarget::Uri { uri: "in".into() },
            identity: identity(None, Some("in.exe")),
            name: None,
        };
        let pins = [
            Pin::Separator(0),
            Pin::Folder(Folder {
                id: 1,
                name: "F".into(),
                apps: vec![inside],
            }),
        ];
        let entries = merge(&pins, &[], &[window(5, identity(None, Some("in.exe")))]);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].kind, Kind::Separator);
        assert_eq!(entries[1].kind, Kind::Folder);
        assert_eq!(entries[1].windows, ids(&[5]));
    }

    #[test]
    fn pins_survive_a_round_trip_through_the_config() {
        let items = vec![
            DockItem::App(PinnedApp::new(AppTarget::Uri { uri: "a:".into() })),
            DockItem::Separator,
            DockItem::Folder(DockFolder {
                name: "F".into(),
                apps: vec![PinnedApp::new(AppTarget::Uri { uri: "b:".into() })],
            }),
        ];
        assert_eq!(items_of(&pins_of(&items)), items);
    }

    #[test]
    fn a_web_app_is_not_merged_into_its_browser() {
        let pinned = [pin("browser", identity(Some("browser"), Some("b.exe")))];
        let windows = [window(1, identity(Some("browser.webapp"), Some("b.exe")))];
        let entries = merge(&pinned, &[], &windows);
        assert!(entries[0].windows.is_empty());
        assert!(!entries[1].pinned);
    }

    #[test]
    fn other_programs_keep_their_order_and_leave_when_closed() {
        let one = window(1, identity(None, Some("one.exe")));
        let two = window(2, identity(Some("pkg!app"), None));
        let first = merge(&[], &[], &[one.clone(), two.clone()]);
        assert_eq!(
            first[1].target,
            AppTarget::Aumid {
                id: "pkg!app".into()
            }
        );

        // Activation moves `two` to the front of the window list only.
        let second = merge(&[], &first, &[two.clone(), one]);
        assert_eq!(second, first);

        let third = merge(&[], &second, &[two]);
        assert_eq!(third.len(), 1);
        assert_eq!(third[0].windows, ids(&[2]));
    }

    #[test]
    fn click_launches_focuses_minimizes_or_cycles() {
        assert_eq!(
            click(&entry(&[]), &snapshot(None), Behavior::default()),
            Click::Launch
        );
        assert_eq!(
            click(&entry(&[1, 2]), &snapshot(Some(9)), Behavior::default()),
            Click::Focus(WindowId::from_raw(1))
        );
        assert_eq!(
            click(&entry(&[1]), &snapshot(Some(1)), Behavior::default()),
            Click::Minimize(WindowId::from_raw(1))
        );
        assert_eq!(
            click(&entry(&[1, 2, 3]), &snapshot(Some(1)), Behavior::default()),
            Click::Focus(WindowId::from_raw(3))
        );
    }

    #[test]
    fn a_click_on_the_active_program_follows_the_settings() {
        let only = Behavior {
            single: ClickActive::Nothing,
            ..Behavior::default()
        };
        assert_eq!(
            click(&entry(&[1]), &snapshot(Some(1)), only),
            Click::Nothing
        );
        let several = Behavior {
            several: ClickMany::Windows,
            ..Behavior::default()
        };
        assert_eq!(
            click(&entry(&[1, 2]), &snapshot(Some(1)), several),
            Click::Windows(WindowId::from_raw(1))
        );
        // A program that is not active is focused whatever the settings say.
        assert_eq!(
            click(&entry(&[1, 2]), &snapshot(Some(9)), several),
            Click::Focus(WindowId::from_raw(1))
        );
    }

    #[test]
    fn attention_comes_first() {
        let mut snapshot = snapshot(Some(1));
        snapshot.attention.insert(WindowId::from_raw(2));
        assert_eq!(state(&entry(&[1, 2]), &snapshot), State::Attention);
        assert_eq!(
            click(&entry(&[1, 2]), &snapshot, Behavior::default()),
            Click::Focus(WindowId::from_raw(2))
        );
    }

    fn placed(id: isize, desktop: u128, on_current_desktop: bool) -> WindowInfo {
        WindowInfo {
            desktop: Some(DesktopId::from_raw(desktop)),
            on_current_desktop,
            ..window(id, identity(None, Some("a.exe")))
        }
    }

    #[test]
    fn windows_of_this_desktop_come_first() {
        let snapshot = Snapshot {
            windows: vec![placed(1, 2, false), placed(2, 1, true)],
            ..Default::default()
        };
        assert_eq!(
            click(&entry(&[1, 2]), &snapshot, Behavior::default()),
            Click::Focus(WindowId::from_raw(2))
        );
    }

    #[test]
    fn without_a_window_here_the_click_changes_the_desktop() {
        let snapshot = Snapshot {
            windows: vec![placed(1, 2, false), placed(2, 3, false)],
            ..Default::default()
        };
        assert_eq!(
            click(&entry(&[1, 2]), &snapshot, Behavior::default()),
            Click::Switch(DesktopId::from_raw(2), WindowId::from_raw(1))
        );
    }
}
