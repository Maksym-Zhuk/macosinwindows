//! Actions on other programs' windows. None of them waits for the target, so a
//! hung program cannot stall the shell.

use std::path::Path;

use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
};
use windows::Win32::UI::Shell::{
    ILCreateFromPathW, IShellDispatch4, SHOpenFolderAndSelectItems, Shell,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetLastActivePopup, GetWindowRect, IsIconic, IsWindowVisible, PostMessageW, SW_MINIMIZE,
    SW_RESTORE, SetForegroundWindow, ShowWindowAsync, WM_CLOSE,
};
use windows::core::HSTRING;

use crate::windows_tracker::WindowId;

/// A rectangle of the screen or of a window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The visible rectangle of a window on the screen in physical pixels, without
/// the invisible resize borders.
pub fn frame(id: WindowId) -> Option<Frame> {
    let mut rect = RECT::default();
    // SAFETY: the out pointer matches the size passed; a stale window errors.
    unsafe {
        let bounds = DwmGetWindowAttribute(
            id.hwnd(),
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        );
        if bounds.is_err() {
            GetWindowRect(id.hwnd(), &mut rect).ok()?;
        }
    }
    let frame = Frame {
        x: rect.left as f32,
        y: rect.top as f32,
        width: (rect.right - rect.left) as f32,
        height: (rect.bottom - rect.top) as f32,
    };
    (frame.width > 0.0 && frame.height > 0.0).then_some(frame)
}

/// Restores the window if needed and gives it (or its modal dialog) the focus.
pub fn focus(id: WindowId) {
    let window = id.hwnd();
    // SAFETY: calls on a destroyed window fail harmlessly.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        let popup = GetLastActivePopup(window);
        let target = if IsWindowVisible(popup).as_bool() {
            popup
        } else {
            window
        };
        if !SetForegroundWindow(target).as_bool() {
            // Windows only lets the process that received the last input do
            // this; a synthetic key press makes the shell that process. The key
            // is one without a meaning: Alt would open the target's menu.
            tap(UNASSIGNED_KEY);
            if !SetForegroundWindow(target).as_bool() {
                tracing::warn!(?id, "cannot focus the window");
            }
        }
    }
}

/// A key code nothing is assigned to.
const UNASSIGNED_KEY: u16 = 0xE8;

fn tap(key: u16) {
    let input = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(key),
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let inputs = [input(KEYBD_EVENT_FLAGS(0)), input(KEYEVENTF_KEYUP)];
    // SAFETY: the array is fully initialised and the size matches `INPUT`.
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

/// Minimizes every window, or brings them all back: what Win+D does. Blocks:
/// call it off the UI thread.
pub fn toggle_desktop() -> windows::core::Result<()> {
    crate::icons::with_com(|| {
        // SAFETY: COM is initialised for this call.
        unsafe {
            let shell: IShellDispatch4 = CoCreateInstance(&Shell, None, CLSCTX_ALL)?;
            shell.ToggleDesktop()
        }
    })
}

/// Brings a minimized window back.
pub fn restore(id: WindowId) {
    // SAFETY: calls on a destroyed window fail harmlessly.
    unsafe {
        let _ = ShowWindowAsync(id.hwnd(), SW_RESTORE);
    }
}

pub fn minimize(id: WindowId) {
    // SAFETY: calls on a destroyed window fail harmlessly.
    unsafe {
        let _ = ShowWindowAsync(id.hwnd(), SW_MINIMIZE);
    }
}

/// Asks the window to close; the program may prompt about unsaved work.
pub fn close(id: WindowId) {
    // SAFETY: posting to a destroyed window fails harmlessly.
    if let Err(error) = unsafe { PostMessageW(Some(id.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) } {
        tracing::warn!(%error, ?id, "cannot close the window");
    }
}

/// Ends the program that owns a window, with no chance to save: the caller
/// has asked first. Explorer and the shell itself are left alone. Returns
/// whether the program was ended.
pub fn terminate(id: WindowId) -> bool {
    let pid = crate::identity::process_id(id.hwnd());
    let app = crate::identity::of_window(id.hwnd());
    let explorer = app
        .exe
        .as_ref()
        .and_then(|path| path.file_name())
        .is_some_and(|name| name.eq_ignore_ascii_case("explorer.exe"));
    // SAFETY: the process handle is closed again; a stale id fails.
    unsafe {
        if pid == 0 || explorer || pid == windows::Win32::System::Threading::GetCurrentProcessId() {
            return false;
        }
        let Ok(process) = windows::Win32::System::Threading::OpenProcess(
            windows::Win32::System::Threading::PROCESS_TERMINATE,
            false,
            pid,
        ) else {
            return false;
        };
        let ended = windows::Win32::System::Threading::TerminateProcess(process, 1).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(process);
        ended
    }
}

/// Opens Explorer with the file selected. Blocks: call it off the UI thread.
pub fn show_in_folder(path: &Path) -> windows::core::Result<()> {
    crate::icons::with_com(|| {
        // SAFETY: the item list is freed after use.
        unsafe {
            let item = ILCreateFromPathW(&HSTRING::from(path.as_os_str()));
            if item.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            let result = SHOpenFolderAndSelectItems(item, None, 0);
            CoTaskMemFree(Some(item as *const _));
            result
        }
    })
}
