// The installed shell opens no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_actions;
mod cheatsheet;
mod desktop;
mod dock;
mod force_quit;
mod frames;
mod gesture_hint;
mod gestures;
mod launcher;
mod logging;
mod menu;
mod motion;
mod notifications;
mod overview;
mod pointer;
mod popup;
mod programs;
mod quick_settings;
mod screens;
mod search;
mod settings;
mod shell;
mod shortcuts;
mod strings;
mod surfaces;
mod switcher;
mod topbar;

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use gpui::{
    App, Bounds, Pixels, QuitMode, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions,
};
use gpui_platform::application;

/// Hides the system taskbar while the shell runs.
const REPLACE_TASKBAR: &str = "--replace-taskbar";
/// Given to the new shell by the old one, which is about to quit.
const RESTARTED: &str = "--restarted";
/// 200 ms each: how long a restarted shell waits for the old one to exit.
const RESTART_WAIT_TRIES: u32 = 50;

/// Starts a new shell and quits this one. Quitting restores the taskbar, and
/// the new shell hides it again if the settings say so.
pub fn restart(cx: &mut App) {
    match std::env::current_exe()
        .and_then(|exe| std::process::Command::new(exe).arg(RESTARTED).spawn())
    {
        Ok(_) => cx.quit(),
        Err(error) => tracing::error!(%error, "cannot restart the shell"),
    }
}
/// Puts the taskbar back and exits; for use after a crash or a kill.
const RESTORE_TASKBAR: &str = "--restore-taskbar";

/// Takes over the system's light or dark mode and accent as they change.
fn follow_theme(cx: &mut App) {
    let (sender, themes) = async_channel::unbounded();
    platform::theme::watch(move |theme| sender.send_blocking(theme).is_ok());
    cx.spawn(async move |cx| {
        while themes.recv().await.is_ok() {
            cx.update(surfaces::apply_theme);
        }
    })
    .detach();
}

/// Remakes the panels when monitors come, go or change.
fn follow_monitors(cx: &mut App) {
    let (sender, changes) = async_channel::unbounded();
    platform::monitors::watch(move || sender.send_blocking(()).is_ok());
    cx.spawn(async move |cx| {
        while changes.recv().await.is_ok() {
            cx.update(surfaces::monitors_changed);
        }
    })
    .detach();
}

/// Applies the config whenever it is changed: in the settings or by hand.
fn follow_config(path: PathBuf, current: config::Config, cx: &mut App) {
    let (sender, changes) = async_channel::unbounded();
    config::watch(path, current, move |config| {
        sender.send_blocking(config).is_ok()
    });
    cx.spawn(async move |cx| {
        while let Ok(config) = changes.recv().await {
            cx.update(|cx| surfaces::apply(config, cx));
        }
    })
    .detach();
}

/// Opens the settings when the shell is started a second time.
fn follow_second_start(cx: &mut App) {
    let (sender, requests) = async_channel::unbounded();
    platform::instance::on_open_request(move || sender.send_blocking(()).is_ok());
    cx.spawn(async move |cx| {
        while requests.recv().await.is_ok() {
            cx.update(settings::open);
        }
    })
    .detach();
}

/// Options common to every shell window.
fn surface_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: screens::containing(bounds),
        titlebar: None,
        focus: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Blurred,
        // GPUI draws a window without the focus at 30 frames a second, and
        // most shell windows never have it while they animate.
        inactive_frame_interval: None,
        ..Default::default()
    }
}

fn main() -> Result<()> {
    logging::init();
    // Without a console the error would be lost.
    run().inspect_err(|error| tracing::error!("{error:#}"))
}

fn run() -> Result<()> {
    let mut replace_taskbar = false;
    let mut restarted = false;
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            RESTORE_TASKBAR => {
                platform::taskbar::restore();
                return Ok(());
            }
            REPLACE_TASKBAR => replace_taskbar = true,
            RESTARTED => restarted = true,
            other => anyhow::bail!("unknown argument {other}"),
        }
    }

    // A restarted shell waits for the old one to let go of the instance lock.
    let mut instance = platform::instance::acquire();
    if restarted {
        for _ in 0..RESTART_WAIT_TRIES {
            if instance.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            instance = platform::instance::acquire();
        }
    }
    let Some(_instance) = instance else {
        // Starting the shell again, from its shortcut or a pinned icon, opens
        // the settings of the one that runs.
        let asked = platform::instance::request_open();
        tracing::warn!(asked, "the shell is already running");
        return Ok(());
    };

    let path = config::default_path().context("config path")?;
    let config =
        config::load_or_init(&path).with_context(|| format!("cannot load {}", path.display()))?;

    // With the taskbar to stay, one left hidden by a crash comes back first.
    if !replace_taskbar && !config.dock.replace_taskbar && platform::taskbar::left_hidden() {
        tracing::warn!("restoring the taskbar left hidden by an earlier run");
        platform::taskbar::restore();
    }

    strings::set_language(config.general.language);

    // Panels are closed and opened again, so closing them all is not the end.
    application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            let desktop = desktop::watch(cx);
            let status = topbar::status::watch(cx);
            cx.set_global(surfaces::Resources {
                config_path: path.clone(),
                desktop: desktop.clone(),
                status: status.clone(),
                force_replace_taskbar: replace_taskbar,
                taskbar_replaced: false,
                config: config.clone(),
                reopening: None,
            });
            surfaces::apply_theme(cx);
            follow_theme(cx);
            follow_monitors(cx);
            surfaces::replace_taskbar(config.dock.replace_taskbar, cx);
            quick_settings::init(status, cx);
            topbar::tray::init(cx);
            search::init(cx);

            if let Err(error) = surfaces::open(&config, cx) {
                tracing::error!(%error, "cannot open the shell");
                cx.quit();
                return;
            }
            gestures::set_sensitivity(config.gestures.sensitivity.factor());
            gestures::set_enabled(config.gestures.enabled, desktop, cx);
            if config.gestures.enabled && config.gestures.hint {
                gesture_hint::show_if_needed(path.clone(), cx);
            }
            shortcuts::watch(&config, cx);
            follow_config(path, config, cx);
            follow_second_start(cx);
        });
    platform::cleanup::run();
    Ok(())
}
