//! The notification centre: a panel at the right edge with the clock, a month
//! and Windows' notifications (`SPEC.md` §9).

mod calendar;
mod view;

use gpui::{App, BorrowAppContext as _, Bounds, point, px, size};

use crate::popup;
use crate::screens;
use crate::shell::Shell;

/// Opens the panel, or closes it.
pub fn toggle(cx: &mut App) {
    if let Some(window) = cx
        .try_global::<Shell>()
        .and_then(|shell| shell.notifications)
        && cx.windows().contains(&window)
        && !crate::motion::is_closing(window, cx)
    {
        popup::close(window, cx);
        return;
    }
    open(cx);
}

fn open(cx: &mut App) {
    let Some(screen) = screens::at_cursor(cx) else {
        return;
    };
    let room = crate::dock::room(cx);
    let theme = cx.global::<ui::Theme>();
    let width = theme.notify_width;
    let top = screen.origin.y + theme.topbar_height + theme.menu_gap;
    // Above the dock, or beside it.
    let height = screen.bottom() - top - px(room.2);
    let target = screen.right() - width - theme.menu_gap - px(room.1);
    // It slides in from just off the screen.
    let bounds = Bounds::new(point(target, top), size(width, height));
    let from = popup::Way::Right(screen.right() - target);
    let opening = popup::open(bounds, screen, from, view::CentreView::new, cx);
    cx.spawn(async move |cx| match opening.await {
        Ok(window) => {
            cx.update(|cx| {
                cx.update_default_global(|shell: &mut Shell, _| {
                    shell.notifications = Some(window);
                });
            });
        }
        Err(error) => tracing::warn!(%error, "cannot open the notification centre"),
    })
    .detach();
}
