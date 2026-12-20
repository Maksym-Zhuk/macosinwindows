//! The dock window.

mod apps;
mod folder;
mod glide;
mod layout;
mod magnify;
mod menu;
mod peek;
mod presence;
mod previews;
mod rows;
mod tooltip;
mod view;

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use config::DockConfig;
use gpui::{App, AppContext as _, BorrowAppContext as _, Bounds, Entity, Pixels, TaskExt as _};
use platform::window_style::SurfaceHandle;

use crate::desktop::Desktop;
use crate::shell::Shell;
use crate::{screens, surface_options};
use layout::Layout;
pub use view::DockView;

/// The area the dock sits in, in logical pixels.
#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }
}

/// Room the dock takes at the left, the right and the bottom of the screen.
pub fn room(cx: &App) -> (f32, f32, f32) {
    let space = f32::from(cx.global::<ui::Theme>().launcher_dock_space);
    match cx
        .global::<crate::surfaces::Resources>()
        .config
        .dock
        .position
    {
        config::DockPosition::Bottom => (0.0, 0.0, space),
        config::DockPosition::Left => (space, 0.0, 0.0),
        config::DockPosition::Right => (0.0, space, 0.0),
    }
}

/// Applies the Win32 styles and puts the window exactly at `bounds`, once GPUI
/// is done with the current update.
fn place(surface: SurfaceHandle, bounds: Bounds<Pixels>, cx: &App) {
    cx.foreground_executor()
        .spawn(async move {
            let result = surface.apply(
                bounds.origin.x.into(),
                bounds.origin.y.into(),
                bounds.size.width.into(),
                bounds.size.height.into(),
            );
            if let Err(error) = result {
                tracing::warn!(%error, "cannot style a shell window");
            }
        })
        .detach();
}

/// Like [`place`], for a window that draws its own panel: no rounding by DWM,
/// so no shadow or frame around the empty room above the panel.
fn place_square(surface: SurfaceHandle, bounds: Bounds<Pixels>, cx: &App) {
    cx.foreground_executor()
        .spawn(async move {
            let result = surface.apply_bar(
                bounds.origin.x.into(),
                bounds.origin.y.into(),
                bounds.size.width.into(),
                bounds.size.height.into(),
            );
            if let Err(error) = result {
                tracing::warn!(%error, "cannot style a shell window");
            }
        })
        .detach();
}

/// Like [`place`], for a window that has just been created.
fn prepare_surface(
    window: &gpui::Window,
    bounds: Bounds<Pixels>,
    cx: &App,
) -> Option<SurfaceHandle> {
    let surface = SurfaceHandle::of(window)
        .inspect_err(|error| tracing::warn!(%error, "cannot style a shell window"))
        .ok()?;
    place(surface, bounds, cx);
    Some(surface)
}

/// `config_path` is where changes of the pinned programs are saved.
pub fn open(
    config: DockConfig,
    config_path: PathBuf,
    desktop: Entity<Desktop>,
    cx: &mut App,
) -> Result<()> {
    let chosen = screens::numbered(config.monitor).map(|monitor| screens::display_id(&monitor));
    let display = cx
        .displays()
        .into_iter()
        .find(|display| Some(display.id()) == chosen)
        .or_else(|| cx.primary_display())
        .context("no display")?;
    let visible = display.visible_bounds();
    let area = Area {
        x: visible.origin.x.into(),
        y: visible.origin.y.into(),
        width: visible.size.width.into(),
        height: visible.size.height.into(),
    };
    // Only the pinned things are known yet; the view resizes itself later.
    let entries = apps::merge(&apps::pins_of(&config.pinned), &[], &[]);
    let cells = rows::Rows::of(&entries, config.show_bin).cells(&entries);
    let bounds = Layout::new(&config, cells).bounds(area);

    // Icons that grow past the panel need a window with nothing behind it, so
    // the panel is drawn by the view and the blur is given up.
    let options = gpui::WindowOptions {
        window_background: if config.magnification {
            gpui::WindowBackgroundAppearance::Transparent
        } else {
            gpui::WindowBackgroundAppearance::Blurred
        },
        ..surface_options(bounds)
    };
    cx.open_window(options, move |window, cx| {
        let surface = prepare_surface(window, bounds, cx);
        if let Some(surface) = surface.filter(|_| config.magnification) {
            place_square(surface, bounds, cx);
        }
        let view =
            cx.new(|cx| view::DockView::new(config, config_path, area, surface, desktop, cx));
        cx.update_default_global(|shell: &mut Shell, _| shell.dock = Some(view.downgrade()));
        view
    })
    .detach_and_log_err(cx);
    Ok(())
}
