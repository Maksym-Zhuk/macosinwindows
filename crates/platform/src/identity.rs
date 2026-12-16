//! Finding out which application a window or a pinned entry belongs to.
//! Every function here blocks: call it off the UI thread, with COM initialised.

use std::path::PathBuf;

use config::AppTarget;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, LPARAM, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetClassNameW, GetWindowThreadProcessId,
};
use windows::core::{BOOL, HSTRING, Interface, PWSTR};

/// What identifies an application. Strings are lower-cased so they compare
/// directly.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppIdentity {
    /// Explicit or package `AppUserModelID`.
    pub aumid: Option<String>,
    /// Full path of the executable.
    pub exe: Option<PathBuf>,
}

fn lower_path(path: &str) -> PathBuf {
    PathBuf::from(path.to_lowercase())
}

/// The class name of a window.
pub(crate) fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: the buffer length is passed along with the buffer.
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

pub(crate) fn process_id(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: `pid` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Identity of the application that owns `hwnd`.
pub(crate) fn of_window(hwnd: HWND) -> AppIdentity {
    // Store applications are hosted in a frame owned by another process; the
    // real one owns a `CoreWindow` child, which is detached while the window
    // is minimized. The frame's own `AppUserModelID` stays either way.
    let pid = if class_name(hwnd) == "ApplicationFrameWindow" {
        hosted_process(hwnd)
    } else {
        Some(process_id(hwnd))
    };
    let (exe, package_aumid) = pid.map(of_process).unwrap_or_default();
    AppIdentity {
        aumid: window_aumid(hwnd)
            .or(package_aumid)
            .map(|id| id.to_lowercase()),
        exe,
    }
}

fn hosted_process(frame: HWND) -> Option<u32> {
    struct Search {
        frame_pid: u32,
        found: Option<u32>,
    }

    unsafe extern "system" fn visit(child: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` points at the `Search` that outlives the enumeration.
        let search = unsafe { &mut *(data.0 as *mut Search) };
        let pid = process_id(child);
        if pid != search.frame_pid && class_name(child) == "Windows.UI.Core.CoreWindow" {
            search.found = Some(pid);
            return false.into();
        }
        true.into()
    }

    let mut search = Search {
        frame_pid: process_id(frame),
        found: None,
    };
    // SAFETY: the callback only runs during this call.
    let _ =
        unsafe { EnumChildWindows(Some(frame), Some(visit), LPARAM((&raw mut search) as isize)) };
    search.found
}

/// Executable path and, for packaged processes, the `AppUserModelID`.
fn of_process(pid: u32) -> (Option<PathBuf>, Option<String>) {
    // SAFETY: the handle is closed before returning; buffers carry their sizes.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return (None, None);
        };

        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        let exe = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
        .ok()
        .map(|()| lower_path(&String::from_utf16_lossy(&buffer[..length as usize])));

        let mut length = buffer.len() as u32;
        let status =
            GetApplicationUserModelId(process, &mut length, Some(PWSTR(buffer.as_mut_ptr())));
        // The reported length includes the terminating zero.
        let aumid = (status == ERROR_SUCCESS && length > 1)
            .then(|| String::from_utf16_lossy(&buffer[..length as usize - 1]));

        let _ = CloseHandle(process);
        (exe, aumid)
    }
}

fn window_aumid(hwnd: HWND) -> Option<String> {
    // SAFETY: the property store is released when dropped.
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }.ok()?;
    string_property(&store, &PKEY_AppUserModel_ID)
}

pub(crate) fn string_property(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    // SAFETY: the variant and the string are both freed after copying.
    unsafe {
        let mut value = store.GetValue(key).ok()?;
        let text = PropVariantToStringAlloc(&value).ok().and_then(|raw| {
            let text = raw.to_string().ok();
            CoTaskMemFree(Some(raw.0 as *const _));
            text
        });
        let _ = PropVariantClear(&mut value);
        text.filter(|text| !text.is_empty())
    }
}

/// Identity a pinned entry will have once it is running.
pub fn of_target(target: &AppTarget) -> AppIdentity {
    crate::icons::with_com(|| match target {
        AppTarget::Aumid { id } => AppIdentity {
            aumid: Some(id.to_lowercase()),
            exe: None,
        },
        AppTarget::Path { path } => {
            let is_link = path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"));
            if is_link {
                of_shortcut(path)
            } else {
                AppIdentity {
                    aumid: None,
                    exe: path.to_str().map(lower_path),
                }
            }
        }
        AppTarget::Uri { .. } => AppIdentity::default(),
    })
}

fn of_shortcut(path: &std::path::Path) -> AppIdentity {
    let load = || -> windows::core::Result<AppIdentity> {
        // SAFETY: standard shell-link loading; buffers carry their sizes.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?
                .Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;

            let mut buffer = [0u16; 1024];
            link.GetPath(&mut buffer, std::ptr::null_mut(), 0)?;
            let length = buffer.iter().position(|&c| c == 0).unwrap_or(0);
            let exe =
                (length > 0).then(|| lower_path(&String::from_utf16_lossy(&buffer[..length])));

            let aumid = link
                .cast::<IPropertyStore>()
                .ok()
                .and_then(|store| string_property(&store, &PKEY_AppUserModel_ID))
                .map(|id| id.to_lowercase());
            Ok(AppIdentity { aumid, exe })
        }
    };
    load()
        .inspect_err(|error| tracing::warn!(%error, path = %path.display(), "bad shortcut"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_targets() {
        let path = AppTarget::Path {
            path: PathBuf::from(r"C:\Windows\Explorer.EXE"),
        };
        assert_eq!(
            of_target(&path).exe,
            Some(PathBuf::from(r"c:\windows\explorer.exe"))
        );
        let packaged = AppTarget::Aumid {
            id: "Vendor.App!Main".into(),
        };
        assert_eq!(
            of_target(&packaged).aumid.as_deref(),
            Some("vendor.app!main")
        );
    }

    #[test]
    fn reads_the_current_process() {
        let (exe, aumid) = of_process(std::process::id());
        assert!(exe.is_some_and(|exe| exe.to_string_lossy().ends_with(".exe")));
        assert_eq!(aumid, None);
    }
}
