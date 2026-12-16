//! Opening and closing the shell's panels, and applying a changed config to the
//! running shell: the panels are simply made again.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context as _, Result};
use config::{Accent, Config, Panels, ThemeChoice, TopBarConfig};
use gpui::{App, BorrowAppContext as _, Entity, Global, Task};
use platform::appbar;

use crate::desktop::Desktop;
use crate::shell::{self, Shell};
use crate::topbar::status::SystemStatus;
use crate::{
    dock, gestures, launcher, overview, screens, search, settings, shortcuts, strings, switcher,
    topbar,
};

/// Time for the closed windows and their reserved strips to be gone.
const RELEASE_TIME: Duration = Duration::from_millis(400);

/// What the panels are made from and keeps living while they are remade.
pub struct Resources {
    pub config_path: PathBuf,
    pub desktop: Entity<Desktop>,
    pub status: Entity<SystemStatus>,
    /// The taskbar is hidden for the whole run, whatever the config says.
    pub force_replace_taskbar: bool,
    /// The shell has hidden the taskbar.
    pub taskbar_replaced: bool,
    /// What the shell is showing now.
    pub config: Config,
    /// Panels waiting to be opened again. A newer wait replaces this one, or
    /// two quick changes would open every panel twice.
    pub reopening: Option<Task<()>>,
}

impl Global for Resources {}

/// Draws with Windows' colours, or the light or dark ones the config asks for.
pub fn apply_theme(cx: &mut App) {
    let system = platform::theme::system_theme();
    let dark = match cx.global::<Resources>().config.general.theme {
        ThemeChoice::System => system.dark,
        ThemeChoice::Light => false,
        ThemeChoice::Dark => true,
    };
    let appearance = &cx.global::<Resources>().config.appearance;
    let accent = accent_color(appearance.accent, dark).unwrap_or(system.accent);
    let icons = cx.global::<Resources>().config.launcher.icon_size;
    let mut theme = ui::Theme::new(dark, accent)
        .with_density(density(appearance.panels))
        .with_launcher_icons(icons);
    let speed = appearance.animations.factor();
    theme = theme.with_speed(speed);
    cx.set_global(theme);
    // Animations of the elements GPUI draws stand still.
    cx.set_reduce_motion(speed.is_none());
    cx.refresh_windows();
}

/// The colour of a chosen accent; on a light theme the lighter shades are
/// darkened to keep their contrast.
fn accent_color(accent: Accent, dark: bool) -> Option<u32> {
    let color = accent.color()?;
    if dark {
        return Some(color);
    }
    let [_, red, green, blue] = color.to_be_bytes();
    let darker = |channel: u8| (f32::from(channel) * 0.62) as u32;
    Some(darker(red) << 16 | darker(green) << 8 | darker(blue))
}

fn density(panels: Panels) -> ui::Density {
    match panels {
        Panels::Clear => ui::Density::Clear,
        Panels::Normal => ui::Density::Normal,
        Panels::Dense => ui::Density::Dense,
        Panels::Solid => ui::Density::Solid,
    }
}

/// Hides the system taskbar or brings it back.
pub fn replace_taskbar(wanted: bool, cx: &mut App) {
    let wanted = wanted || cx.global::<Resources>().force_replace_taskbar;
    if wanted == cx.global::<Resources>().taskbar_replaced {
        return;
    }
    if wanted {
        platform::cleanup::add(platform::taskbar::restore);
        if let Err(error) = platform::taskbar::replace() {
            tracing::warn!(%error, "cannot save the taskbar state");
            return;
        }
    } else {
        platform::taskbar::restore();
    }
    cx.global_mut::<Resources>().taskbar_replaced = wanted;
}

/// Opens the dock, the bar and the hidden windows. Fails only without a dock.
pub fn open(config: &Config, cx: &mut App) -> Result<()> {
    let resources = cx.global::<Resources>();
    let path = resources.config_path.clone();
    let desktop = resources.desktop.clone();
    let status = resources.status.clone();

    dock::open(config.dock.clone(), path.clone(), desktop.clone(), cx)
        .context("cannot open the dock")?;
    if config.topbar.enabled
        && let Err(error) = topbar::open(desktop.clone(), status, cx)
    {
        tracing::error!(%error, "cannot open the top bar");
    }
    if let Err(error) = launcher::open(
        config.launcher.clone(),
        &config.dock.programs(),
        path.clone(),
        cx,
    ) {
        tracing::error!(%error, "cannot open the launcher");
    }
    if let Err(error) = overview::open(desktop.clone(), cx) {
        tracing::error!(%error, "cannot open the overview");
    }
    if let Err(error) = search::open(config.search.clone(), desktop.clone(), cx) {
        tracing::error!(%error, "cannot open the search");
    }
    if let Err(error) = switcher::open(desktop, cx) {
        tracing::error!(%error, "cannot open the desktop switcher");
    }
    let follow = screens::follow_pointer(cx);
    cx.update_default_global(|shell: &mut Shell, _| shell.follow = follow);
    Ok(())
}

/// Gives back the reserved space and closes every window but the settings.
fn close(cx: &mut App) {
    let dock = shell::dock(cx)
        .and_then(|dock| dock.read_with(cx, |dock, _| dock.surface()).ok().flatten());
    let bars: Vec<_> = dock.into_iter().chain(shell::bars(cx)).collect();
    // Explorer answers with messages to our windows: outside any update.
    cx.foreground_executor()
        .spawn(async move {
            for surface in bars {
                appbar::release(surface);
            }
        })
        .detach();

    let settings = cx.try_global::<Shell>().and_then(|shell| shell.settings);
    for window in cx.windows() {
        if Some(window) != settings {
            // A window already on its way out is fine.
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    }
    cx.update_default_global(|shell: &mut Shell, _| {
        *shell = Shell {
            settings,
            ..Shell::default()
        };
    });
}

/// Whether the panels have to be made again for the new settings. Theme,
/// shortcuts, gestures and the taskbar change without that; the pinned programs
/// are what the dock and the launcher already show.
fn panels_differ(old: &Config, new: &Config) -> bool {
    let shown = |config: &Config| {
        let mut config = config.clone();
        config.dock.pinned.clear();
        config.dock.replace_taskbar = false;
        // These are read as they are used.
        let kept = Config::default().dock;
        config.dock.tooltips = kept.tooltips;
        config.dock.tooltip_delay_ms = kept.tooltip_delay_ms;
        config.dock.click_active = kept.click_active;
        config.dock.click_many = kept.click_many;
        config.dock.thumbnails = kept.thumbnails;
        config.dock.magnify_ms = kept.magnify_ms;
        let bar = Config::default().topbar;
        config.topbar = TopBarConfig {
            enabled: config.topbar.enabled,
            auto_hide: config.topbar.auto_hide,
            ..bar
        };
        config.quick_settings = Default::default();
        config.general.theme = ThemeChoice::System;
        config.appearance = Default::default();
        config.hotkeys = Default::default();
        config.gestures = Default::default();
        config.launcher = Default::default();
        config
    };
    shown(old) != shown(new)
}

/// Takes over a config that was changed while the shell runs.
pub fn apply(config: Config, cx: &mut App) {
    let before = std::mem::replace(&mut cx.global_mut::<Resources>().config, config.clone());
    tracing::info!("applying the changed settings");
    strings::set_language(config.general.language);
    settings::reload(&config, cx);
    replace_taskbar(config.dock.replace_taskbar, cx);
    topbar::tray::follow_config(cx);
    shortcuts::set(&config, cx);
    apply_theme(cx);
    let desktop = cx.global::<Resources>().desktop.clone();
    gestures::set_sensitivity(config.gestures.sensitivity.factor());
    gestures::set_enabled(config.gestures.enabled, desktop, cx);
    if panels_differ(&before, &config) {
        remake(config, cx);
    }
}

/// Opens the panels afresh for monitors that were added, removed or rescaled.
pub fn monitors_changed(cx: &mut App) {
    tracing::info!("the monitors changed");
    match config::load_or_init(&cx.global::<Resources>().config_path) {
        Ok(config) => {
            cx.global_mut::<Resources>().config = config.clone();
            settings::reload(&config, cx);
            remake(config, cx);
        }
        Err(error) => tracing::warn!(%error, "cannot read the settings; panels stay"),
    }
}

fn remake(config: Config, cx: &mut App) {
    close(cx);
    let waiting = cx.spawn(async move |cx| {
        cx.background_executor().timer(RELEASE_TIME).await;
        cx.update(|cx| {
            if let Err(error) = open(&config, cx) {
                tracing::error!(%error, "cannot open the panels again");
            }
        });
    });
    // Replacing the earlier wait cancels it.
    cx.global_mut::<Resources>().reopening = Some(waiting);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_panels_show_makes_them_be_made_again() {
        let old = Config::default();
        let mut new = old.clone();
        new.general.theme = ThemeChoice::Dark;
        new.hotkeys.search = "Ctrl+Alt+J".into();
        new.gestures.enabled = false;
        new.dock.replace_taskbar = true;
        new.launcher.capture_win_key = false;
        new.appearance.accent = Accent::Teal;
        new.appearance.animations = config::Animations::Slow;
        new.topbar.seconds = true;
        new.topbar.date = config::DateStyle::Hidden;
        new.dock.tooltips = false;
        new.dock.click_many = config::ClickMany::Windows;
        new.gestures.actions.pinch = config::GestureAction::None;
        new.quick_settings.tiles.clear();
        assert!(!panels_differ(&old, &new));

        let mut changed = old.clone();
        changed.dock.icon_size = 40.0;
        assert!(panels_differ(&old, &changed));
        let mut changed = old.clone();
        changed.general.language = config::Language::En;
        assert!(panels_differ(&old, &changed));
        let mut changed = old.clone();
        changed.topbar.enabled = false;
        assert!(panels_differ(&old, &changed));
        let mut changed = old.clone();
        changed.topbar.auto_hide = true;
        assert!(panels_differ(&old, &changed));
        let mut changed = old.clone();
        changed.dock.show_bin = false;
        assert!(panels_differ(&old, &changed));
    }
}
