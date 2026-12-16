//! The system status as GPUI state, shared by the bar and the volume popup.

use gpui::{App, AppContext as _, Entity};
use platform::status::Status;

#[derive(Default)]
pub struct SystemStatus {
    pub status: Status,
}

/// Starts the status watcher. Observe the entity to follow it.
pub fn watch(cx: &mut App) -> Entity<SystemStatus> {
    let status = cx.new(|_| SystemStatus::default());
    let (sender, receiver) = async_channel::unbounded();
    platform::status::start(move |status| sender.send_blocking(status).is_ok());

    let updated = status.downgrade();
    cx.spawn(async move |cx| {
        while let Ok(status) = receiver.recv().await {
            let alive = updated.update(cx, |system, cx| {
                system.status = status;
                cx.notify();
            });
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
    status
}
