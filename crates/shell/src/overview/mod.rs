//! The window overview: all windows of the desktop side by side, or all windows
//! of one program (`SPEC.md` §6).

mod layout;
mod view;

use anyhow::{Context as _, Result};
use gpui::{App, AppContext as _, BorrowAppContext as _, Entity, TaskExt as _, WindowOptions};
use platform::window_style::SurfaceHandle;
use platform::windows_tracker::WindowId;

use crate::desktop::Desktop;
use crate::programs::{active_program, running_app};
use crate::screens::{self, Place};
use crate::shell::{self, Shell};
use crate::{launcher, surface_options};

pub use view::{Mode, OverviewView};

/// Creates the hidden overview window.
pub fn open(desktop: Entity<Desktop>, cx: &mut App) -> Result<()> {
    let bounds = cx.primary_display().context("no display")?.bounds();
    let options = WindowOptions {
        show: false,
        ..surface_options(bounds)
    };
    let window = cx.open_window(options, move |window, cx| {
        let surface = SurfaceHandle::of(window)
            .inspect_err(|error| tracing::warn!(%error, "cannot style the overview"))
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
                        tracing::warn!(%error, "cannot style the overview");
                    }
                })
                .detach();
        }
        let screen = (bounds.size.width.into(), bounds.size.height.into());
        cx.new(|cx| view::OverviewView::new(desktop, surface, screen, window, cx))
    });
    cx.spawn(async move |cx| {
        let window = window.await?;
        cx.update(|cx| {
            cx.update_default_global(|shell: &mut Shell, _| shell.overview = Some(window));
        });
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
    Ok(())
}

/// Opens the overview of the current desktop, or closes what is open.
pub fn toggle(cx: &mut App) {
    if shell::overview_visible(cx) {
        with_view(cx, |view, _, cx| view.dismiss(cx));
    } else {
        show(Mode::All, cx);
    }
}

/// The same for the windows of the program in use.
pub fn toggle_program(desktop: &Entity<Desktop>, cx: &mut App) {
    if shell::overview_visible(cx) {
        with_view(cx, |view, _, cx| view.dismiss(cx));
        return;
    }
    if let Some((key, _)) = active_program(&desktop.read(cx).snapshot) {
        show(Mode::Program(key), cx);
    }
}

/// Shows all windows of the program that owns `window`.
pub fn show_program_of(desktop: &Entity<Desktop>, window: WindowId, cx: &mut App) {
    let snapshot = &desktop.read(cx).snapshot;
    let found = snapshot.windows.iter().find(|found| found.id == window);
    if let Some((key, _)) = found.and_then(|found| running_app(&found.app)) {
        show(Mode::Program(key), cx);
    }
}

/// Fingers moving up or down began to bring the overview or take it away.
pub fn gesture_begin(desktop: &Entity<Desktop>, up: bool, cx: &mut App) {
    let mode = if up {
        Some(Mode::All)
    } else {
        active_program(&desktop.read(cx).snapshot).map(|(key, _)| Mode::Program(key))
    };
    if !shell::overview_visible(cx) {
        launcher::hide(false, cx);
    }
    with_view(cx, move |view, window, cx| {
        view.gesture_begin(up, mode, window, cx);
    });
}

pub fn gesture_update(progress: f32, cx: &mut App) {
    with_view(cx, move |view, _, cx| view.gesture_update(progress, cx));
}

pub fn gesture_end(commit: bool, cx: &mut App) {
    with_view(cx, move |view, _, cx| view.gesture_end(commit, cx));
}

/// Fingers or keys began to move the desktops. True when the overview of the
/// desktops is up and takes the movement: its grids slide, it stays open.
pub fn turn_begin(cx: &mut App) -> bool {
    shell::overview_visible(cx) && ask(cx, |view, _, cx| view.turn_begin(cx)).unwrap_or(false)
}

/// Fingers hold the grids of the desktops.
pub fn turning(cx: &mut App) -> bool {
    shell::overview_visible(cx) && ask(cx, |view, _, _| view.turning()).unwrap_or(false)
}

pub fn turn_follow(position: f32, cx: &mut App) {
    with_view(cx, move |view, _, cx| view.turn_follow(position, cx));
}

pub fn turn_release(position: f32, velocity: f32, cx: &mut App) {
    with_view(cx, move |view, _, cx| {
        view.turn_release(position, velocity, cx);
    });
}

/// Slides the grids to the next desktop; true when the overview took it.
pub fn turn_step(step: i32, cx: &mut App) -> bool {
    shell::overview_visible(cx)
        && ask(cx, move |view, _, cx| view.turn_step(step, cx)).unwrap_or(false)
}

/// Closes without giving the focus back, for something else taking over.
pub fn hide(cx: &mut App) {
    if shell::overview_visible(cx) {
        with_view(cx, |view, _, cx| view.hide_now(None, cx));
    }
}

fn show(mode: Mode, cx: &mut App) {
    launcher::hide(false, cx);
    crate::search::hide(cx);
    with_view(cx, move |view, window, cx| view.show(mode, window, cx));
}

fn with_view(
    cx: &mut App,
    act: impl FnOnce(&mut OverviewView, &mut gpui::Window, &mut gpui::Context<OverviewView>),
) {
    ask(cx, act);
}

/// Like [`with_view`], giving back what `act` answers.
fn ask<R>(
    cx: &mut App,
    act: impl FnOnce(&mut OverviewView, &mut gpui::Window, &mut gpui::Context<OverviewView>) -> R,
) -> Option<R> {
    let window = shell::overview(cx)?;
    window
        .update(cx, act)
        .inspect_err(|error| tracing::warn!(%error, "the overview window is gone"))
        .ok()
}
