//! The status bar across the top of the screen (`SPEC.md` §4).

mod menus;
pub(crate) mod status;
pub(crate) mod tray;
mod view;
pub(crate) mod volume;

use anyhow::Result;
use gpui::{App, AppContext as _, BorrowAppContext as _, Bounds, Entity, TaskExt as _, size};
use platform::monitors;
use platform::window_style::SurfaceHandle;

use crate::desktop::Desktop;
use crate::shell::Shell;
use crate::{screens, surface_options};
pub(crate) use view::TopBarView;

/// Opens the popup of the background icons, as the shortcut asks.
pub fn open_tray(cx: &mut App) {
    let views = cx
        .try_global::<Shell>()
        .map(|shell| shell.bar_views.clone())
        .unwrap_or_default();
    if let Some(view) = views.into_iter().find_map(|view| view.upgrade()) {
        view.update(cx, |view, cx| view.open_tray_here(cx));
    }
}

pub fn open(
    desktop: Entity<Desktop>,
    system: Entity<status::SystemStatus>,
    cx: &mut App,
) -> Result<()> {
    let height = cx.global::<ui::Theme>().topbar_height;
    let monitors = monitors::all();
    anyhow::ensure!(!monitors.is_empty(), "no display");

    // One on every monitor.
    for monitor in monitors {
        let screen = screens::bounds(&monitor);
        let bounds = Bounds::new(screen.origin, size(screen.size.width, height));
        let (desktop, system) = (desktop.clone(), system.clone());
        cx.open_window(surface_options(bounds), move |window, cx| {
            let surface = SurfaceHandle::of(window)
                .inspect_err(|error| tracing::warn!(%error, "cannot style the top bar"))
                .ok();
            cx.update_default_global(|shell: &mut Shell, _| shell.bars.extend(surface));
            let view = cx.new(|cx| TopBarView::new(surface, desktop, system, screen, cx));
            cx.update_default_global(|shell: &mut Shell, _| shell.bar_views.push(view.downgrade()));
            view
        })
        .detach_and_log_err(cx);
    }
    Ok(())
}
