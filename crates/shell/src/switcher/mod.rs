//! Sliding from one desktop to the next, after the fingers on the touchpad or
//! on a shortcut (`SPEC.md` §7).

mod view;

use anyhow::{Context as _, Result};
use gpui::{
    App, AppContext as _, BorrowAppContext as _, Entity, TaskExt as _, WindowBackgroundAppearance,
    WindowOptions,
};
use platform::window_style::SurfaceHandle;

use crate::desktop::Desktop;
use crate::screens::{self, Place};
use crate::shell::{self, Shell};
use crate::{launcher, overview, surface_options};

pub use view::SwitcherView;
// The overview slides its desktops by the same rules.
pub(crate) use view::{resist, target};

/// Creates the hidden window.
pub fn open(desktop: Entity<Desktop>, cx: &mut App) -> Result<()> {
    let bounds = cx.primary_display().context("no display")?.bounds();
    let options = WindowOptions {
        show: false,
        window_background: WindowBackgroundAppearance::Opaque,
        ..surface_options(bounds)
    };
    let window = cx.open_window(options, move |window, cx| {
        let surface = SurfaceHandle::of(window)
            .inspect_err(|error| tracing::warn!(%error, "cannot style the desktop switcher"))
            .ok();
        if let Some(surface) = surface {
            screens::follow(surface, Place::Cover, cx);
        }
        if let Some(surface) = surface {
            cx.foreground_executor()
                .spawn(async move {
                    // A bar the size of the screen: square, and it never takes
                    // the focus.
                    let applied = surface.apply_bar(
                        bounds.origin.x.into(),
                        bounds.origin.y.into(),
                        bounds.size.width.into(),
                        bounds.size.height.into(),
                    );
                    if let Err(error) = applied {
                        tracing::warn!(%error, "cannot style the desktop switcher");
                    }
                })
                .detach();
        }
        let screen = (bounds.size.width.into(), bounds.size.height.into());
        cx.new(|cx| view::SwitcherView::new(desktop, surface, screen, cx))
    });
    cx.spawn(async move |cx| {
        let window = window.await?;
        cx.update(|cx| {
            cx.update_default_global(|shell: &mut Shell, _| shell.switcher = Some(window));
        });
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
    Ok(())
}

/// The fingers began to move the desktops.
///
/// With the overview of the desktops up, it is its grids that slide: the
/// overview stays and takes the movement.
pub fn begin(cx: &mut App) {
    if overview::turn_begin(cx) {
        return;
    }
    close_overlays(cx);
    with_view(cx, |view, window, cx| {
        view.begin(window, cx);
    });
}

/// `position` counts desktops from the one the swipe began on; positive is
/// towards the next one.
pub fn follow(position: f32, cx: &mut App) {
    if overview::turning(cx) {
        overview::turn_follow(position, cx);
        return;
    }
    with_view(cx, move |view, _, cx| view.follow(position, cx));
}

/// The fingers left the pad, moving at `velocity` desktops per second.
pub fn release(position: f32, velocity: f32, cx: &mut App) {
    if overview::turning(cx) {
        overview::turn_release(position, velocity, cx);
        return;
    }
    with_view(cx, move |view, _, cx| view.release(position, velocity, cx));
}

pub fn cancel(cx: &mut App) {
    release(0.0, 0.0, cx);
}

/// Slides to the neighbouring desktop by itself; `step` is 1 or -1.
pub fn step(step: i32, cx: &mut App) {
    if overview::turn_step(step, cx) {
        return;
    }
    close_overlays(cx);
    with_view(cx, move |view, window, cx| view.step(step, window, cx));
}

/// The overview and the launcher belong to the desktop that is being left.
fn close_overlays(cx: &mut App) {
    overview::hide(cx);
    if shell::launcher_visible(cx) {
        launcher::hide(false, cx);
    }
}

/// The window of the dock and of the bar stay on screen while desktops slide.
fn raise_bars(cx: &mut App) {
    let dock = shell::dock(cx)
        .and_then(|dock| dock.read_with(cx, |dock, _| dock.surface()).ok().flatten());
    for surface in dock.into_iter().chain(shell::bars(cx)) {
        surface.raise();
    }
}

fn with_view(
    cx: &mut App,
    act: impl FnOnce(&mut SwitcherView, &mut gpui::Window, &mut gpui::Context<SwitcherView>),
) {
    if let Some(window) = shell::switcher(cx)
        && let Err(error) = window.update(cx, act)
    {
        tracing::warn!(%error, "the desktop switcher window is gone");
    }
}
