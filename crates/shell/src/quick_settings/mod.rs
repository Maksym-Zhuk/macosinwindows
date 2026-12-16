//! Quick settings: the panel under the top bar with Wi-Fi, Bluetooth,
//! brightness, sound and what is playing (`SPEC.md` §8).

mod grid;
mod view;

use gpui::{App, AppContext as _, BorrowAppContext as _, Bounds, Entity, Global, point, size};
use platform::wifi;

use crate::popup::{self, Placement};
use crate::screens;
use crate::shell::Shell;
use crate::topbar::status::SystemStatus;

pub use view::QuickView;

/// The Wi-Fi state, followed for as long as the shell runs.
#[derive(Default)]
pub struct WifiModel {
    pub state: wifi::State,
}

/// What the panel shares with the rest of the shell.
struct Models {
    status: Entity<SystemStatus>,
    wifi: Entity<WifiModel>,
}

impl Global for Models {}

/// Starts following what the panel shows.
pub fn init(status: Entity<SystemStatus>, cx: &mut App) {
    let model = cx.new(|_| WifiModel::default());
    let (sender, receiver) = async_channel::unbounded();
    wifi::start(move |state| sender.send_blocking(state).is_ok());
    let updated = model.downgrade();
    cx.spawn(async move |cx| {
        while let Ok(state) = receiver.recv().await {
            let alive = updated.update(cx, |model, cx| {
                model.state = state;
                cx.notify();
            });
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
    cx.set_global(Models {
        status,
        wifi: model,
    });
}

/// The page the panel shows when it opens next.
static START_ON_BLUETOOTH: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Opens the panel on its Bluetooth page, or closes it.
pub fn toggle_bluetooth(cx: &mut App) {
    START_ON_BLUETOOTH.store(true, std::sync::atomic::Ordering::SeqCst);
    toggle(cx);
}

/// Opens the panel, or closes it.
pub fn toggle(cx: &mut App) {
    if let Some(window) = cx.try_global::<Shell>().and_then(|shell| shell.quick)
        && cx.windows().contains(&window)
        && !crate::motion::is_closing(window, cx)
    {
        START_ON_BLUETOOTH.store(false, std::sync::atomic::Ordering::SeqCst);
        popup::close(window, cx);
        return;
    }
    open(cx);
}

fn open(cx: &mut App) {
    let Some(models) = cx.try_global::<Models>() else {
        return;
    };
    let (status, wifi) = (models.status.clone(), models.wifi.clone());
    let Some(screen) = screens::at_cursor(cx) else {
        return;
    };
    let theme = cx.global::<ui::Theme>();
    let width = theme.quick_width;
    let top = screen.origin.y + theme.topbar_height + theme.menu_gap;
    let left = screen.right() - width - theme.menu_gap;
    // Set right once its contents are known.
    let height = theme.quick_tile_height * 4.;
    let bounds = Bounds::new(point(left, top), size(width, height));
    let bounds = popup::bounds(
        Placement::Below {
            left: bounds.origin.x,
            top: screen.origin.y + theme.topbar_height,
        },
        width,
        height,
        theme.menu_gap,
        screen,
    );
    platform::wifi::scan();
    let opening = popup::open(
        bounds,
        screen,
        popup::Way::Drop,
        move |window, cx| QuickView::new(status, wifi, window, cx),
        cx,
    );
    cx.spawn(async move |cx| match opening.await {
        Ok(window) => {
            cx.update(|cx| {
                cx.update_default_global(|shell: &mut Shell, _| shell.quick = Some(window));
            });
        }
        Err(error) => tracing::warn!(%error, "cannot open quick settings"),
    })
    .detach();
}
