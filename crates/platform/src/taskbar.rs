//! Hiding the system taskbar and putting it back.
//!
//! Before anything changes, the original state goes to a file, so that
//! [`restore`] works even after the shell was killed.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Shell::{
    ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, IsWindowVisible, SW_HIDE, SW_SHOWNA, ShowWindow,
};
use windows::core::{PCWSTR, w};

/// How often the taskbar is hidden again if something brought it back.
const REHIDE: Duration = Duration::from_millis(500);

static REPLACING: AtomicBool = AtomicBool::new(false);

fn state_file() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(r"macosinwindows\taskbar-state.toml")
}

/// The taskbars of all monitors.
fn taskbars() -> Vec<HWND> {
    let mut found = Vec::new();
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut previous = None;
        // SAFETY: walking top-level windows by class has no preconditions.
        while let Ok(window) = unsafe { FindWindowExW(None, previous, class, PCWSTR::null()) } {
            // Ours stands in for the tray, and stays.
            if !crate::tray::is_own(window) {
                found.push(window);
            }
            previous = Some(window);
        }
    }
    found
}

fn app_bar_data() -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        ..Default::default()
    }
}

fn auto_hides() -> bool {
    // SAFETY: `cbSize` is set.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut app_bar_data()) };
    state as u32 & ABS_AUTOHIDE != 0
}

fn set_auto_hide(on: bool) {
    let mut data = app_bar_data();
    data.hWnd = taskbars().first().copied().unwrap_or_default();
    data.lParam = LPARAM(if on { ABS_AUTOHIDE as isize } else { 0 });
    // SAFETY: `cbSize` is set.
    unsafe {
        SHAppBarMessage(ABM_SETSTATE, &mut data);
    }
}

fn hide_windows() {
    for window in taskbars() {
        // SAFETY: a stale handle fails harmlessly.
        unsafe {
            if IsWindowVisible(window).as_bool() {
                let _ = ShowWindow(window, SW_HIDE);
            }
        }
    }
}

/// Hides the taskbar and keeps it hidden until [`restore`].
pub fn replace() -> std::io::Result<()> {
    let file = state_file();
    // An existing file holds the true original state of an earlier run.
    if !file.exists() {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&file, format!("auto_hide = {}\n", auto_hides()))?;
    }
    REPLACING.store(true, Ordering::SeqCst);
    // Auto-hide releases the screen space; hiding the window removes the rest.
    set_auto_hide(true);
    hide_windows();
    thread::Builder::new()
        .name("taskbar-hider".into())
        .spawn(|| {
            while REPLACING.load(Ordering::SeqCst) {
                hide_windows();
                thread::sleep(REHIDE);
            }
        })?;
    Ok(())
}

/// Shows the taskbar and restores its auto-hide setting. Harmless when nothing
/// was changed.
pub fn restore() {
    REPLACING.store(false, Ordering::SeqCst);
    for window in taskbars() {
        // SAFETY: a stale handle fails harmlessly.
        unsafe {
            let _ = ShowWindow(window, SW_SHOWNA);
        }
    }
    let file = state_file();
    let Ok(state) = std::fs::read_to_string(&file) else {
        return;
    };
    set_auto_hide(was_auto_hiding(&state));
    if let Err(error) = std::fs::remove_file(&file) {
        tracing::warn!(%error, "cannot remove the taskbar state file");
    }
}

/// Whether an earlier run left the taskbar changed.
pub fn left_hidden() -> bool {
    state_file().exists()
}

fn was_auto_hiding(state: &str) -> bool {
    state.lines().any(|line| line.trim() == "auto_hide = true")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_saved_state() {
        assert!(was_auto_hiding("auto_hide = true\n"));
        assert!(!was_auto_hiding("auto_hide = false\n"));
        assert!(!was_auto_hiding(""));
    }
}
