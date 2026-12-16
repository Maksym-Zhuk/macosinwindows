//! Popups come and go with a short movement: they fade in while moving a few
//! pixels from the place they open at, and fade out again when they close. The
//! frames are made by `platform::motion`; this decides what to play and takes
//! care of a window that is on its way out.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui::{AnyWindowHandle, App, Global, Window, WindowId};
use platform::motion::{self, Pose};
use platform::window_style::SurfaceHandle;

/// How long after its time a closing window may stay, should no frame come.
const GRACE: Duration = Duration::from_millis(300);

/// Which way popups came from, and which are leaving.
#[derive(Default)]
struct Motion {
    /// Where a window started from, relative to its place, so that it can go
    /// back the same way.
    offsets: HashMap<WindowId, (f32, f32)>,
    closing: HashSet<WindowId>,
}

impl Global for Motion {}

/// A popup that has been created and is about to be placed. `offset` is how far
/// from its place it starts: a negative `y` comes down from above, a positive
/// one up from below. Call it where the window is first styled, outside any
/// update.
pub fn appear(surface: SurfaceHandle, at: (f32, f32), offset: (f32, f32), theme: &ui::Theme) {
    if !theme.animated {
        return;
    }
    let (x, y) = at;
    motion::play(
        surface,
        Pose {
            alpha: 0.0,
            x: x + offset.0,
            y: y + offset.1,
        },
        Pose { alpha: 1.0, x, y },
        theme.motion_open,
        false,
        || {},
    );
}

/// Remembers the way a window came, for its leaving.
pub fn remember(window: WindowId, offset: (f32, f32), cx: &mut App) {
    cx.default_global::<Motion>().offsets.insert(window, offset);
}

/// Whether the window is on its way out and counts as closed.
pub fn is_closing(window: AnyWindowHandle, cx: &App) -> bool {
    cx.try_global::<Motion>()
        .is_some_and(|motion| motion.closing.contains(&window.window_id()))
}

/// Closes the window with the movement, or at once when animations are off.
pub fn leave(window: &mut Window, cx: &mut App) {
    let handle = window.window_handle();
    let id = handle.window_id();
    if is_closing(handle, cx) {
        return;
    }
    let theme = cx.global::<ui::Theme>();
    let (animated, time) = (theme.animated, theme.motion_close);
    let surface = SurfaceHandle::of(window).ok();
    let origin = surface.and_then(|surface| surface.origin());
    let (Some(surface), Some((x, y)), true) = (surface, origin, animated) else {
        window.remove_window();
        return;
    };
    let motion = cx.default_global::<Motion>();
    motion.closing.insert(id);
    let back = motion.offsets.get(&id).copied().unwrap_or_default();

    let (sender, finished) = async_channel::bounded::<()>(1);
    motion::play(
        surface,
        Pose { alpha: 1.0, x, y },
        Pose {
            alpha: 0.0,
            x: x + back.0,
            y: y + back.1,
        },
        time,
        true,
        move || {
            let _ = sender.send_blocking(());
        },
    );
    // Whichever comes first: the movement ending, or the time running out.
    for wait in [None, Some(time + GRACE)] {
        let finished = finished.clone();
        cx.spawn(async move |cx| {
            match wait {
                None => {
                    let _ = finished.recv().await;
                }
                Some(wait) => cx.background_executor().timer(wait).await,
            }
            cx.update(|cx| remove(handle, cx));
        })
        .detach();
    }
}

/// Takes the window away, once.
fn remove(handle: AnyWindowHandle, cx: &mut App) {
    let id = handle.window_id();
    let motion = cx.default_global::<Motion>();
    motion.offsets.remove(&id);
    if motion.closing.remove(&id) {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

/// Shows a window that is kept hidden between uses (the launcher, the search):
/// it fades in where it is. `show` makes it visible and returns what the
/// caller wants back.
pub fn fade_in<R>(surface: SurfaceHandle, theme: &ui::Theme, show: impl FnOnce() -> R) -> R {
    let Some((x, y)) = surface.origin().filter(|_| theme.animated) else {
        return show();
    };
    // One on its way out starts again from how far it has faded.
    if !motion::busy(surface) {
        surface.set_alpha(0.0);
    }
    let shown = show();
    motion::play(
        surface,
        Pose { alpha: 0.0, x, y },
        Pose { alpha: 1.0, x, y },
        theme.motion_open,
        false,
        || {},
    );
    shown
}

/// Fades a window out, then calls `then` (which hides it) on another thread.
/// The window is left fully opaque for the next time.
pub fn fade_out(surface: SurfaceHandle, theme: &ui::Theme, then: impl FnOnce() + Send + 'static) {
    let Some((x, y)) = surface.origin().filter(|_| theme.animated) else {
        then();
        return;
    };
    motion::play(
        surface,
        Pose { alpha: 1.0, x, y },
        Pose { alpha: 0.0, x, y },
        theme.motion_close,
        true,
        move || {
            then();
            surface.set_alpha(1.0);
            surface.set_click_through(false);
        },
    );
}

/// Brings a hidden bar or panel in from `offset` away from its place `at`
/// (negative `y`: from above), without fading.
pub fn slide_in(surface: SurfaceHandle, at: (f32, f32), offset: f32, theme: &ui::Theme) {
    let (x, y) = at;
    if !theme.animated {
        surface.move_to(x, y);
        surface.set_visible(true);
        return;
    }
    surface.move_to(x, y + offset);
    surface.set_visible(true);
    motion::play(
        surface,
        Pose {
            alpha: 1.0,
            x,
            y: y + offset,
        },
        Pose { alpha: 1.0, x, y },
        theme.slide_duration,
        false,
        || {},
    );
}

/// The reverse: the bar goes out to `offset` away from its place, then hides
/// and is put back in its place for the next time.
pub fn slide_out(surface: SurfaceHandle, at: (f32, f32), offset: f32, theme: &ui::Theme) {
    let (x, y) = at;
    if !theme.animated {
        surface.set_visible(false);
        return;
    }
    motion::play(
        surface,
        Pose { alpha: 1.0, x, y },
        Pose {
            alpha: 1.0,
            x,
            y: y + offset,
        },
        theme.slide_duration,
        true,
        move || {
            surface.set_visible(false);
            surface.move_to(x, y);
            surface.set_click_through(false);
        },
    );
}
