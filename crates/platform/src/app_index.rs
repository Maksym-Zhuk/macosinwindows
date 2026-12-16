//! The programs the launcher offers: Start menu shortcuts plus everything in
//! `shell:AppsFolder`, which also holds the packaged applications.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use config::AppTarget;
use windows::Win32::Globalization::{CSTR_LESS_THAN, CompareStringEx, LINGUISTIC_IGNORECASE};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_CommonPrograms, FOLDERID_Programs,
    IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SHGetKnownFolderPath,
    SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{GUID, w};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedApp {
    pub name: String,
    pub target: AppTarget,
}

/// Every installed program, sorted the way Windows sorts names. Blocks for a
/// noticeable time: call it off the UI thread.
pub fn scan() -> Vec<IndexedApp> {
    crate::icons::with_com(|| {
        let shortcuts = [FOLDERID_Programs, FOLDERID_CommonPrograms]
            .iter()
            .filter_map(known_folder)
            .flat_map(|folder| shortcuts_under(&folder))
            .collect();
        let folder = apps_folder()
            .inspect_err(|error| tracing::warn!(%error, "cannot list the applications folder"))
            .unwrap_or_default();
        let mut apps = merge(shortcuts, folder);
        apps.sort_by(|a, b| compare_names(&a.name, &b.name));
        apps
    })
}

/// Shortcuts win over the folder entries of the same name, so that a desktop
/// program is pinned by the file its windows can be matched to.
fn merge(shortcuts: Vec<(String, PathBuf)>, folder: Vec<(String, String)>) -> Vec<IndexedApp> {
    let mut seen = HashSet::new();
    let shortcuts = shortcuts.into_iter().map(|(name, path)| IndexedApp {
        name,
        target: AppTarget::Path { path },
    });
    let folder = folder
        .into_iter()
        // Web links show up in the folder as well.
        .filter(|(_, id)| !id.starts_with("http:") && !id.starts_with("https:"))
        .map(|(name, id)| IndexedApp {
            name,
            target: AppTarget::Aumid { id },
        });
    shortcuts
        .chain(folder)
        .filter(|app| seen.insert(app.name.to_lowercase()))
        .collect()
}

/// Linguistic, case-insensitive order in the user's locale.
pub fn compare_names(a: &str, b: &str) -> std::cmp::Ordering {
    let wide = |text: &str| text.encode_utf16().collect::<Vec<_>>();
    let (a, b) = (wide(a), wide(b));
    // SAFETY: the locale name is the user default (null) and both slices are
    // passed with their lengths. An empty slice is valid too.
    let result =
        unsafe { CompareStringEx(w!(""), LINGUISTIC_IGNORECASE, &a, &b, None, None, None) };
    match result {
        CSTR_LESS_THAN => std::cmp::Ordering::Less,
        value if value.0 == 2 => std::cmp::Ordering::Equal,
        _ => std::cmp::Ordering::Greater,
    }
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the returned string is read once and then freed.
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(raw.0 as *const _));
        path
    }
}

fn display_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    // SAFETY: the returned string is read once and then freed.
    unsafe {
        let raw = item.GetDisplayName(kind).ok()?;
        let text = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const _));
        text.filter(|text| !text.trim().is_empty())
    }
}

/// All `.lnk` files below `folder`, with the names Explorer shows for them.
fn shortcuts_under(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
            {
                continue;
            }
            let target = AppTarget::Path { path: path.clone() };
            let name = crate::icons::display_name(&target)
                .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()));
            if let Some(name) = name {
                found.push((name, path));
            }
        }
    }
    // A stable order makes the choice between two equal names repeatable.
    found.sort_by(|a, b| a.1.cmp(&b.1));
    found
}

/// Display names and `AppUserModelID`s of the applications folder.
fn apps_folder() -> windows::core::Result<Vec<(String, String)>> {
    let mut apps = Vec::new();
    // SAFETY: standard shell enumeration; the items are released when dropped.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            let mut fetched = 0;
            items.Next(&mut next, Some(&mut fetched))?;
            let Some(item) = next[0].take().filter(|_| fetched == 1) else {
                break;
            };
            let name = display_name(&item, SIGDN_NORMALDISPLAY);
            let id = display_name(&item, SIGDN_PARENTRELATIVEPARSING);
            if let (Some(name), Some(id)) = (name, id) {
                apps.push((name, id));
            }
        }
    }
    Ok(apps)
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::*;

    fn pair(name: &str, value: &str) -> (String, String) {
        (name.to_owned(), value.to_owned())
    }

    #[test]
    fn a_shortcut_hides_the_folder_entry_of_the_same_name() {
        let apps = merge(
            vec![("Notepad".to_owned(), PathBuf::from(r"C:\a\Notepad.lnk"))],
            vec![
                pair("notepad", "Microsoft.Notepad!App"),
                pair("Calculator", "Microsoft.Calc!App"),
                pair("Website", "https://example.com"),
            ],
        );
        assert_eq!(apps.len(), 2);
        assert!(matches!(apps[0].target, AppTarget::Path { .. }));
        assert_eq!(apps[1].name, "Calculator");
    }

    #[test]
    fn names_sort_without_case_and_in_alphabet_order() {
        assert_eq!(compare_names("abc", "ABC"), Ordering::Equal);
        assert_eq!(compare_names("apple", "Banana"), Ordering::Less);
        assert_eq!(compare_names("є", "ж"), Ordering::Less);
    }

    #[test]
    fn lists_the_installed_programs() {
        let apps = scan();
        assert!(apps.len() > 10, "only {} programs", apps.len());
    }
}
