//! The launcher: a full-screen list of programs with search (`SPEC.md` §5).

mod actions;
mod grid;
pub(crate) mod search;
mod view;

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use config::{LauncherConfig, PinnedApp};
use gpui::{App, AppContext as _, BorrowAppContext as _, TaskExt as _, WindowOptions};
use platform::window_style::SurfaceHandle;

use crate::screens::{self, Place};
use crate::shell::{self, Shell};
use crate::surface_options;

pub use view::LauncherView;

/// Creates the hidden launcher window. On the first run its pinned programs are
/// a copy of the dock's.
pub fn open(
    config: LauncherConfig,
    dock_pins: &[PinnedApp],
    config_path: PathBuf,
    cx: &mut App,
) -> Result<()> {
    let pinned = config.pinned.unwrap_or_else(|| {
        view::save_pinned(config_path.clone(), dock_pins.to_vec(), cx);
        dock_pins.to_vec()
    });
    let bounds = cx.primary_display().context("no display")?.bounds();
    let options = WindowOptions {
        show: false,
        ..surface_options(bounds)
    };
    let window = cx.open_window(options, move |window, cx| {
        let surface = SurfaceHandle::of(window)
            .inspect_err(|error| tracing::warn!(%error, "cannot style the launcher"))
            .ok();
        if let Some(surface) = surface {
            screens::follow(surface, Place::Cover, cx);
        }
        if let Some(surface) = surface {
            cx.foreground_executor()
                .spawn(async move {
                    let applied = surface.apply_overlay(
                        bounds.origin.x.into(),
                        bounds.origin.y.into(),
                        bounds.size.width.into(),
                        bounds.size.height.into(),
                    );
                    if let Err(error) = applied {
                        tracing::warn!(%error, "cannot style the launcher");
                    }
                })
                .detach();
        }
        let width = bounds.size.width;
        cx.new(|cx| view::LauncherView::new(pinned, config_path, surface, width, window, cx))
    });
    cx.spawn(async move |cx| {
        let window = window.await?;
        cx.update(|cx| {
            cx.update_default_global(|shell: &mut Shell, _| shell.launcher = Some(window));
        });
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
    Ok(())
}

pub fn toggle(cx: &mut App) {
    if shell::launcher_visible(cx) {
        hide(true, cx);
    } else {
        crate::overview::hide(cx);
        crate::search::hide(cx);
        with_view(cx, |view, window, cx| view.show(window, cx));
    }
}

/// With `restore` the window that had the focus before gets it back.
pub fn hide(restore: bool, cx: &mut App) {
    with_view(cx, move |view, _, cx| view.hide(restore, cx));
}

fn with_view(
    cx: &mut App,
    act: impl FnOnce(&mut LauncherView, &mut gpui::Window, &mut gpui::Context<LauncherView>),
) {
    if let Some(window) = shell::launcher(cx)
        && let Err(error) = window.update(cx, act)
    {
        tracing::warn!(%error, "the launcher window is gone");
    }
}
