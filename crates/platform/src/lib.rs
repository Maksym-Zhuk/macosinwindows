//! All Win32 / WinRT access lives in this crate. The public API is safe Rust.

#![cfg(windows)]

pub mod app_index;
pub mod appbar;
pub mod audio;
pub mod autostart;
pub mod bluetooth;
pub mod brightness;
pub mod cleanup;
pub mod clock;
pub mod desktops;
pub mod file_search;
pub mod hotkeys;
pub mod icons;
pub mod identity;
pub mod instance;
pub mod keyboard;
pub mod language;
pub mod launch;
pub mod media;
pub mod monitors;
pub mod motion;
pub mod notifications;
pub mod power;
pub mod radios;
pub mod recycle_bin;
pub mod status;
pub mod taskbar;
pub mod theme;
pub mod thumbnails;
pub mod touchpad;
pub mod tray;
pub mod wifi;
pub mod window_ops;
pub mod window_style;
pub mod windows_tracker;

use windows::core::HSTRING;

/// The shell "parsing name" used to open a target or to query its icon.
fn parsing_name(target: &config::AppTarget) -> HSTRING {
    use config::AppTarget;
    match target {
        AppTarget::Path { path } => HSTRING::from(path.as_os_str()),
        AppTarget::Aumid { id } => HSTRING::from(format!(r"shell:AppsFolder\{id}")),
        AppTarget::Uri { uri } => HSTRING::from(uri.as_str()),
    }
}
