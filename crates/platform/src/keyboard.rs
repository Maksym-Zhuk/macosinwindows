//! Keyboard layouts: which one the active window uses, and switching it.

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Globalization::{
    GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SNATIVEDISPLAYNAME, LOCALE_SNATIVELANGUAGENAME,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW,
    WM_INPUTLANGCHANGEREQUEST,
};
use windows::core::PCWSTR;

use crate::windows_tracker::WindowId;

/// One installed keyboard layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    id: isize,
    /// Three letters in the language's own script, such as "УКР".
    pub label: String,
    /// The language and country in its own words.
    pub name: String,
}

/// The first three letters of the language's own name, upper-cased.
fn label(language: &str) -> String {
    language
        .chars()
        .take(3)
        .flat_map(char::to_uppercase)
        .collect()
}

/// Some languages write their own name in lower case.
fn capitalized(text: String) -> String {
    let mut characters = text.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => text,
    }
}

fn locale_info(locale: PCWSTR, kind: u32) -> Option<String> {
    let mut buffer = [0u16; 128];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetLocaleInfoEx(locale, kind, Some(&mut buffer)) };
    let length = usize::try_from(length).ok()?.checked_sub(1)?;
    Some(String::from_utf16_lossy(&buffer[..length]))
}

fn describe(layout: HKL) -> Option<Layout> {
    // The low word of a layout handle is its language.
    let language = (layout.0 as usize & 0xFFFF) as u32;
    let mut locale = [0u16; 85];
    // SAFETY: the buffer is passed with its length.
    if unsafe { LCIDToLocaleName(language, Some(&mut locale), 0) } == 0 {
        return None;
    }
    let locale = PCWSTR(locale.as_ptr());
    Some(Layout {
        id: layout.0 as isize,
        label: label(&locale_info(locale, LOCALE_SNATIVELANGUAGENAME)?),
        name: capitalized(locale_info(locale, LOCALE_SNATIVEDISPLAYNAME)?),
    })
}

/// The window that receives typing: the focused one, which differs from the
/// foreground window for store applications.
fn typing_window() -> Option<windows::Win32::Foundation::HWND> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is sized and initialised.
    unsafe {
        let window = if GetGUIThreadInfo(0, &mut info).is_ok() && !info.hwndFocus.is_invalid() {
            info.hwndFocus
        } else {
            GetForegroundWindow()
        };
        (!window.is_invalid()).then_some(window)
    }
}

/// The typing window and its thread, unless it belongs to the shell itself,
/// whose layout says nothing about the user's work.
fn foreign_window() -> Option<(windows::Win32::Foundation::HWND, u32)> {
    let window = typing_window()?;
    let mut process = 0;
    // SAFETY: a stale handle yields zero, and `process` is a valid pointer.
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    (thread != 0 && process != std::process::id()).then_some((window, thread))
}

/// The window a layout change should go to. Take it before a menu of the shell
/// takes the focus.
pub fn target() -> Option<WindowId> {
    foreign_window().map(|(window, _)| WindowId::from_raw(window.0 as isize))
}

/// The layout of the window being typed into; `None` while that is the shell.
pub fn current() -> Option<Layout> {
    let (_, thread) = foreign_window()?;
    // SAFETY: a finished thread yields a null layout.
    describe(unsafe { GetKeyboardLayout(thread) })
}

/// The layouts the user can switch between.
pub fn installed() -> Vec<Layout> {
    // SAFETY: without a buffer only the count is returned.
    let count = unsafe { GetKeyboardLayoutList(None) };
    let empty = HKL(std::ptr::null_mut());
    let mut layouts = vec![empty; usize::try_from(count).unwrap_or(0)];
    // SAFETY: the slice is passed with its length.
    let filled = unsafe { GetKeyboardLayoutList(Some(&mut layouts)) };
    layouts.truncate(usize::try_from(filled).unwrap_or(0));
    layouts.into_iter().filter_map(describe).collect()
}

/// Asks the window to use the layout. Some programs, consoles among them,
/// ignore the request.
pub fn switch(window: WindowId, layout: &Layout) {
    // SAFETY: posting to a destroyed window fails harmlessly.
    let posted = unsafe {
        PostMessageW(
            Some(window.hwnd()),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(layout.id),
        )
    };
    if let Err(error) = posted {
        tracing::warn!(%error, "cannot switch the keyboard layout");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_label_is_the_start_of_the_native_name() {
        assert_eq!(label("українська"), "УКР");
        assert_eq!(label("English"), "ENG");
        assert_eq!(label("is"), "IS");
        assert_eq!(capitalized("українська".into()), "Українська");
        assert_eq!(capitalized(String::new()), "");
    }

    #[test]
    fn at_least_one_layout_is_installed() {
        let layouts = installed();
        assert!(!layouts.is_empty());
        assert!(layouts.iter().all(|layout| !layout.label.is_empty()));
    }
}
