//! Which monitor a window goes on. GPUI's coordinates are each monitor's
//! physical pixels divided by its scale.

use std::time::Duration;

use gpui::{App, BorrowAppContext as _, Bounds, DisplayId, Pixels, Task, point, px, size};
use platform::monitors::{self, Monitor};
use platform::window_style::SurfaceHandle;

use crate::shell::Shell;

/// How often the pointer is followed to another monitor.
const FOLLOW: Duration = Duration::from_millis(200);

/// Where a window that is made hidden belongs on a monitor.
#[derive(Debug, Clone, Copy)]
pub enum Place {
    /// Over all of it.
    Cover,
    /// Centred, this far below the top, keeping its height.
    Field {
        width: Pixels,
        top: Pixels,
        height: Pixels,
    },
}

pub fn bounds(monitor: &Monitor) -> Bounds<Pixels> {
    let logical = |value: i32| px(value as f32 / monitor.scale);
    Bounds::new(
        point(logical(monitor.left), logical(monitor.top)),
        size(logical(monitor.width), logical(monitor.height)),
    )
}

pub fn display_id(monitor: &Monitor) -> DisplayId {
    DisplayId::new(monitor.id)
}

/// The monitor a point of GPUI's coordinates is on.
fn under(monitors: &[Monitor], x: Pixels, y: Pixels) -> Option<&Monitor> {
    monitors.iter().find(|monitor| {
        let physical = |value: Pixels| (f32::from(value) * monitor.scale) as i32;
        monitor.contains(physical(x), physical(y))
    })
}

/// The monitor a window with these bounds opens on.
pub fn containing(area: Bounds<Pixels>) -> Option<DisplayId> {
    let monitors = monitors::all();
    let centre = area.center();
    under(&monitors, centre.x, centre.y).map(display_id)
}

/// The monitor numbered as in the config, the primary one if there is no such.
pub fn numbered(number: u32) -> Option<Monitor> {
    let monitors = monitors::all();
    let index = usize::try_from(number).ok()?.checked_sub(1);
    index
        .and_then(|index| monitors.get(index))
        .or_else(|| monitors.first())
        .copied()
}

/// The bounds of the monitor with the pointer.
pub fn at_cursor(cx: &App) -> Option<Bounds<Pixels>> {
    monitors::at_cursor()
        .map(|monitor| bounds(&monitor))
        .or_else(|| cx.primary_display().map(|display| display.bounds()))
}

/// Has the hidden window follow the pointer from monitor to monitor.
pub fn follow(surface: SurfaceHandle, place: Place, cx: &mut App) {
    cx.update_default_global(|shell: &mut Shell, _| shell.hidden.push((surface, place)));
}

fn move_to(surface: SurfaceHandle, place: Place, monitor: &Monitor) {
    match place {
        Place::Cover => surface.place(monitor.left, monitor.top, monitor.width, monitor.height),
        Place::Field { width, top, height } => {
            let physical = |value: Pixels| (f32::from(value) * monitor.scale).round() as i32;
            let width = physical(width);
            surface.place(
                monitor.left + (monitor.width - width) / 2,
                monitor.top + physical(top),
                width,
                physical(height),
            );
        }
    }
}

/// Keeps the hidden windows on the monitor with the pointer, so that each is
/// already there when it is shown. Needed only with several monitors.
pub fn follow_pointer(cx: &mut App) -> Option<Task<()>> {
    if monitors::all().len() < 2 {
        return None;
    }
    Some(cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(FOLLOW).await;
            let Some(monitor) = monitors::at_cursor() else {
                continue;
            };
            let windows = cx.update(|cx| cx.global::<Shell>().hidden.clone());
            // Moving sends messages to the windows: outside any update.
            for (surface, place) in windows {
                let there = surface.monitor().is_some_and(|on| on.id == monitor.id);
                if !there && !surface.is_visible() {
                    move_to(surface, place, &monitor);
                }
            }
        }
    }))
}
