//! The search field in the middle of the screen: programs, settings, files,
//! sums, shell commands and the web (`SPEC.md` §10).

mod calc;
mod commands;
mod results;
mod settings;
mod units;
mod view;

use anyhow::{Context as _, Result};
use config::SearchConfig;
use gpui::{
    App, AppContext as _, BorrowAppContext as _, Bounds, Entity, Global, TaskExt as _,
    WindowOptions, point, size,
};
use platform::file_search::Hit;
use platform::window_style::SurfaceHandle;

use crate::desktop::Desktop;
use crate::screens::{self, Place};
use crate::shell::{self, Shell};
use crate::{launcher, overview, surface_options};

pub use view::SearchView;

/// The newest answer of the file search, for the query it answers.
#[derive(Default)]
pub struct Files {
    pub query: String,
    pub hits: Vec<Hit>,
}

struct FilesModel(Entity<Files>);

impl Global for FilesModel {}

/// Starts the file search thread, once for the whole run. It waits for queries,
/// which are only sent while the config asks for files.
pub fn init(cx: &mut App) {
    let model = cx.new(|_| Files::default());
    let (sender, receiver) = async_channel::unbounded();
    platform::file_search::start(move |query, hits| sender.send_blocking((query, hits)).is_ok());
    let updated = model.downgrade();
    cx.spawn(async move |cx| {
        while let Ok((query, hits)) = receiver.recv().await {
            let alive = updated.update(cx, |model, cx| {
                model.query = query;
                model.hits = hits;
                cx.notify();
            });
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
    cx.set_global(FilesModel(model));
}

/// Creates the hidden search window.
pub fn open(config: SearchConfig, desktop: Entity<Desktop>, cx: &mut App) -> Result<()> {
    let screen = cx.primary_display().context("no display")?.bounds();
    let theme = cx.global::<ui::Theme>();
    let width = theme.search_width;
    let top = theme.search_top;
    let origin = point(
        screen.origin.x + (screen.size.width - width) / 2.,
        screen.origin.y + top,
    );
    let bounds = Bounds::new(origin, size(width, theme.search_field_height));
    let options = WindowOptions {
        show: false,
        ..surface_options(bounds)
    };
    let window = cx.open_window(options, move |window, cx| {
        let surface = SurfaceHandle::of(window)
            .inspect_err(|error| tracing::warn!(%error, "cannot style the search"))
            .ok();
        if let Some(surface) = surface {
            let place = Place::Field {
                width: bounds.size.width,
                top,
                height: bounds.size.height,
            };
            screens::follow(surface, place, cx);
            cx.foreground_executor()
                .spawn(async move {
                    let applied = surface.apply_hidden_menu(
                        bounds.origin.x.into(),
                        bounds.origin.y.into(),
                        bounds.size.width.into(),
                        bounds.size.height.into(),
                    );
                    if let Err(error) = applied {
                        tracing::warn!(%error, "cannot style the search");
                    }
                })
                .detach();
        }
        let found = cx.global::<FilesModel>().0.clone();
        cx.new(|cx| view::SearchView::new(config, desktop, found, surface, window, cx))
    });
    cx.spawn(async move |cx| {
        let window = window.await?;
        cx.update(|cx| {
            cx.update_default_global(|shell: &mut Shell, _| shell.search = Some(window));
        });
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
    Ok(())
}

/// Opens the search, or closes it.
pub fn toggle(cx: &mut App) {
    if shell::search_visible(cx) {
        with_view(cx, |view, _, cx| view.hide(true, cx));
    } else {
        launcher::hide(false, cx);
        overview::hide(cx);
        with_view(cx, |view, window, cx| view.show(window, cx));
    }
}

/// Closes without giving the focus back, for something else taking over.
pub fn hide(cx: &mut App) {
    if shell::search_visible(cx) {
        with_view(cx, |view, _, cx| view.hide(false, cx));
    }
}

fn with_view(
    cx: &mut App,
    act: impl FnOnce(&mut SearchView, &mut gpui::Window, &mut gpui::Context<SearchView>),
) {
    if let Some(window) = shell::search(cx)
        && let Err(error) = window.update(cx, act)
    {
        tracing::warn!(%error, "the search window is gone");
    }
}
