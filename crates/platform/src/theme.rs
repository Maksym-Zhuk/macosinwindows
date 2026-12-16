//! The user's light/dark mode and accent colour.

use std::sync::mpsc;
use std::thread;

use windows::Foundation::TypedEventHandler;
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RegSetKeyValueW};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{PCWSTR, w};

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemTheme {
    pub dark: bool,
    /// `0xRRGGBB`
    pub accent: u32,
}

impl Default for SystemTheme {
    fn default() -> Self {
        Self {
            dark: true,
            accent: 0x0078D4,
        }
    }
}

pub fn system_theme() -> SystemTheme {
    read().unwrap_or_default()
}

fn read() -> windows::core::Result<SystemTheme> {
    theme_of(&UISettings::new()?)
}

fn theme_of(settings: &UISettings) -> windows::core::Result<SystemTheme> {
    let background = settings.GetColorValue(UIColorType::Background)?;
    // In dark mode the lighter accent shade keeps enough contrast.
    let dark = background.R < 128;
    let accent = settings.GetColorValue(if dark {
        UIColorType::AccentLight2
    } else {
        UIColorType::Accent
    })?;
    Ok(SystemTheme {
        dark,
        accent: u32::from_be_bytes([0, accent.R, accent.G, accent.B]),
    })
}

/// Reports the theme every time the user changes it. `publish` runs on a
/// background thread and returning `false` stops it.
pub fn watch(mut publish: impl FnMut(SystemTheme) -> bool + Send + 'static) {
    let spawned = thread::Builder::new().name("theme".into()).spawn(move || {
        let (sender, changes) = mpsc::channel();
        // The settings object must live as long as the notifications.
        let watched = UISettings::new().and_then(|settings| {
            settings.ColorValuesChanged(&TypedEventHandler::new(move |_, _| {
                // Fails only while shutting down.
                let _ = sender.send(());
                Ok(())
            }))?;
            Ok(settings)
        });
        let settings = match watched {
            Ok(settings) => settings,
            Err(error) => {
                tracing::warn!(%error, "theme changes will not be noticed");
                return;
            }
        };
        let mut last = theme_of(&settings).ok();
        while changes.recv().is_ok() {
            let now = theme_of(&settings).ok();
            if now != last {
                last = now;
                if let Some(theme) = now
                    && !publish(theme)
                {
                    return;
                }
            }
        }
    });
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot start the theme watcher");
    }
}

/// Switches Windows and its programs between dark and light. Only for a click
/// of the user's. Blocks while other programs are told.
pub fn set_dark(dark: bool) -> windows::core::Result<()> {
    let light = u32::from(!dark);
    for value in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
        // SAFETY: the data is a `u32` of the size passed.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PERSONALIZE,
                value,
                REG_DWORD.0,
                Some((&raw const light).cast()),
                size_of::<u32>() as u32,
            )
        }
        .ok()?;
    }
    let setting = w!("ImmersiveColorSet");
    // SAFETY: the string is static; hung windows are skipped.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(setting.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
    Ok(())
}
