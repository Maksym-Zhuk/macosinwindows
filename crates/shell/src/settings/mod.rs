//! The settings window: everything in `config.toml` with switches and fields
//! (`SPEC.md` §13). Every change is written to the file at once, and the shell
//! takes it over from there.

mod items;
mod view;

use std::path::PathBuf;

use config::Config;
use gpui::{
    App, AppContext as _, BorrowAppContext as _, Bounds, TitlebarOptions,
    WindowBackgroundAppearance, WindowBounds, WindowOptions, point, size,
};

use crate::screens;
use crate::shell::Shell;
use crate::strings;
use crate::surfaces::Resources;

/// Opens the window, or brings the open one forward.
pub fn open(cx: &mut App) {
    if let Some(window) = cx.try_global::<Shell>().and_then(|shell| shell.settings)
        && cx.windows().contains(&window)
    {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let path: PathBuf = cx.global::<Resources>().config_path.clone();
    let theme = cx.global::<ui::Theme>();
    let size = size(theme.settings_width, theme.settings_height);
    let screen = screens::at_cursor(cx);
    let bounds = screen.map(|screen| {
        let origin = point(
            screen.origin.x + (screen.size.width - size.width) / 2.,
            screen.origin.y + (screen.size.height - size.height) / 2.,
        );
        WindowBounds::Windowed(Bounds::new(origin, size))
    });
    let options = WindowOptions {
        window_bounds: bounds,
        display_id: screen.and_then(screens::containing),
        titlebar: Some(TitlebarOptions {
            title: Some(strings::get().settings_title.into()),
            ..Default::default()
        }),
        window_background: WindowBackgroundAppearance::MicaBackdrop,
        window_min_size: Some(size),
        ..Default::default()
    };
    let opening = cx.open_window(options, move |window, cx| {
        cx.new(|cx| view::SettingsView::new(path, window, cx))
    });
    cx.spawn(async move |cx| match opening.await {
        Ok(window) => cx.update(|cx| {
            let handle = window.into();
            cx.update_default_global(|shell: &mut Shell, _| shell.settings = Some(handle));
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }),
        Err(error) => tracing::warn!(%error, "cannot open the settings"),
    })
    .detach();
}

/// Brings the open window up to date with a changed config.
pub fn reload(config: &Config, cx: &mut App) {
    let window = cx
        .try_global::<Shell>()
        .and_then(|shell| shell.settings)
        .and_then(|window| window.downcast::<view::SettingsView>());
    if let Some(window) = window {
        // A closed window has nothing to show.
        let _ = window.update(cx, |view, window, cx| view.reload(config, window, cx));
    }
}
