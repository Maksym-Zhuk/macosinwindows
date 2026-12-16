//! The windows and virtual desktops, followed once and shared by the dock and
//! the top bar.

use gpui::{App, AppContext as _, Context, Entity};
use platform::desktops::{self, DesktopId};
use platform::windows_tracker::{Snapshot, WindowId, WindowInfo};

#[derive(Default)]
pub struct Desktop {
    pub snapshot: Snapshot,
    pub desktops: desktops::State,
    /// Windows the shell has minimized, for "show all".
    pub hidden: Vec<WindowId>,
}

/// Puts what a watcher thread sends into the entity.
fn follow<T: Send + 'static>(
    desktop: &Entity<Desktop>,
    receiver: async_channel::Receiver<T>,
    apply: fn(&mut Desktop, T),
    cx: &mut App,
) {
    let updated = desktop.downgrade();
    cx.spawn(async move |cx| {
        while let Ok(value) = receiver.recv().await {
            let alive = updated.update(cx, |desktop, cx: &mut Context<Desktop>| {
                apply(desktop, value);
                cx.notify();
            });
            if alive.is_err() {
                break;
            }
        }
    })
    .detach();
}

/// Starts the watchers. Observe the entity to follow them.
pub fn watch(cx: &mut App) -> Entity<Desktop> {
    let desktop = cx.new(|_| Desktop::default());

    let (sender, windows) = async_channel::unbounded();
    platform::windows_tracker::start(move |snapshot| sender.send_blocking(snapshot).is_ok());
    follow(
        &desktop,
        windows,
        |desktop, snapshot| desktop.snapshot = snapshot,
        cx,
    );

    let (sender, states) = async_channel::unbounded();
    desktops::start(move |state| sender.send_blocking(state).is_ok());
    follow(
        &desktop,
        states,
        |desktop, state| desktop.desktops = state,
        cx,
    );

    desktop
}

/// Whether a window that is on screen belongs to the desktop `id`. `current`
/// says that this is the desktop on screen, which is all a window can be asked
/// about when Windows has not told which desktop it is on.
pub fn on_desktop(window: &WindowInfo, id: DesktopId, current: bool) -> bool {
    !window.minimized
        && match window.desktop {
            Some(own) => own == id,
            None => current && window.on_current_desktop,
        }
}

/// Where the focus may go back to: the window that had it. If that one is on
/// another desktop, giving it the focus would take the user back there, so the
/// topmost window of this desktop gets it instead.
pub fn to_refocus(snapshot: &Snapshot, previous: Option<WindowId>) -> Option<WindowId> {
    let previous = previous?;
    match snapshot.windows.iter().find(|window| window.id == previous) {
        Some(window) if !window.on_current_desktop => snapshot
            .windows
            .iter()
            .find(|window| window.on_current_desktop && !window.minimized)
            .map(|window| window.id),
        // On this desktop, or not a window of a program (a dialog, say).
        _ => Some(previous),
    }
}

/// [`to_refocus`] with the windows the shell knows now.
pub fn refocus_target(previous: Option<WindowId>, cx: &App) -> Option<WindowId> {
    let resources = cx.try_global::<crate::surfaces::Resources>()?;
    to_refocus(&resources.desktop.read(cx).snapshot, previous)
}

#[cfg(test)]
mod tests {
    use platform::identity::AppIdentity;
    use platform::windows_tracker::WindowInfo;

    use super::*;

    fn window(id: isize, here: bool) -> WindowInfo {
        WindowInfo {
            id: WindowId::from_raw(id),
            title: String::new(),
            app: AppIdentity::default(),
            minimized: false,
            desktop: None,
            on_current_desktop: here,
        }
    }

    fn id(raw: isize) -> Option<WindowId> {
        Some(WindowId::from_raw(raw))
    }

    #[test]
    fn a_window_belongs_to_the_desktop_it_is_on() {
        let one = DesktopId::from_raw(1);
        let two = DesktopId::from_raw(2);
        let mut here = window(1, true);
        here.desktop = Some(one);
        assert!(on_desktop(&here, one, true));
        assert!(!on_desktop(&here, two, false));
        // Without a known desktop only the one on screen can be told.
        let unknown = window(2, true);
        assert!(on_desktop(&unknown, one, true));
        assert!(!on_desktop(&unknown, two, false));
        let mut minimized = window(3, true);
        minimized.minimized = true;
        assert!(!on_desktop(&minimized, one, true));
    }

    #[test]
    fn the_focus_never_goes_back_to_another_desktop() {
        let snapshot = Snapshot {
            windows: vec![window(1, false), window(2, true), window(3, true)],
            ..Default::default()
        };
        // A window of the desktop on screen keeps the focus it had.
        assert_eq!(to_refocus(&snapshot, id(3)), id(3));
        // One on another desktop gives way to the topmost one here.
        assert_eq!(to_refocus(&snapshot, id(1)), id(2));
        // Nothing known about a window: it is left to get the focus.
        assert_eq!(to_refocus(&snapshot, id(9)), id(9));
        assert_eq!(to_refocus(&snapshot, None), None);
        // Nothing to give it to.
        let alone = Snapshot {
            windows: vec![window(1, false)],
            ..Default::default()
        };
        assert_eq!(to_refocus(&alone, id(1)), None);
    }
}
