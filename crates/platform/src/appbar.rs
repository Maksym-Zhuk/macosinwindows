//! Reserving a strip at an edge of a monitor, as the taskbar does,
//! so that maximized windows stop at the shell's bars.
//!
//! `reserve` talks to Explorer synchronously and makes Windows send messages
//! back, so call it on the UI thread outside any GPUI update.

use std::sync::OnceLock;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    ABN_POSCHANGED, APPBARDATA, DefSubclassProc, RemoveWindowSubclass, SHAppBarMessage,
    SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    RegisterWindowMessageW, WM_APP, WM_DISPLAYCHANGE, WM_NCDESTROY,
};
use windows::core::w;

use crate::window_style::SurfaceHandle;

const CALLBACK: u32 = WM_APP + 1;
const SUBCLASS_ID: usize = 2;

/// The screen edge a strip is attached to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellEvent {
    /// The free space or the screen changed: reserve again.
    PositionChanged,
    /// Explorer restarted and forgot the reservation: register again.
    ShellRestarted,
}

/// Where the reserved strip ended up, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    pub x: f32,
    pub width: f32,
    pub top: f32,
    pub bottom: f32,
}

type Notify = Box<dyn Fn(ShellEvent) + Send + Sync>;

static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

/// Reports shell changes that concern the window. Call once per window.
pub fn watch(surface: SurfaceHandle, notify: impl Fn(ShellEvent) + Send + Sync + 'static) {
    // Owned by the window; freed when the window is destroyed.
    let notify = Box::into_raw(Box::new(Box::new(notify) as Notify));
    // SAFETY: the subclass procedure is a `'static` function, and the data
    // pointer stays valid until the procedure frees it.
    unsafe {
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
        let watching = SetWindowSubclass(
            surface.hwnd(),
            Some(on_message),
            SUBCLASS_ID,
            notify as usize,
        );
        if !watching.as_bool() {
            drop(Box::from_raw(notify));
            tracing::warn!("cannot watch for shell changes");
        }
    }
}

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    let notify = data as *mut Notify;
    let moved = message == CALLBACK && wparam.0 == ABN_POSCHANGED as usize;
    let event = if moved || message == WM_DISPLAYCHANGE {
        Some(ShellEvent::PositionChanged)
    } else if TASKBAR_CREATED.get() == Some(&message) {
        Some(ShellEvent::ShellRestarted)
    } else {
        None
    };
    // SAFETY: `data` is the box made by `watch`, freed only below.
    unsafe {
        if let Some(event) = event {
            (*notify)(event);
        }
        if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(on_message), SUBCLASS_ID);
            drop(Box::from_raw(notify));
        }
        // Forwarding the unchanged message.
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}

/// What a burst of events amounts to. Bars tell each other that they moved, so
/// several events often wait at once; answering them one by one keeps it going.
pub fn coalesce(first: ShellEvent, more: impl IntoIterator<Item = ShellEvent>) -> ShellEvent {
    more.into_iter().fold(first, |merged, event| {
        if event == ShellEvent::ShellRestarted {
            event
        } else {
            merged
        }
    })
}

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: CALLBACK,
        ..Default::default()
    }
}

/// The part of `area` that is `height` pixels thick at `edge`.
fn strip_at(area: RECT, edge: Edge, height: i32) -> RECT {
    match edge {
        Edge::Left => RECT {
            right: area.left + height,
            ..area
        },
        Edge::Right => RECT {
            left: area.right - height,
            ..area
        },
        Edge::Top => RECT {
            bottom: area.top + height,
            ..area
        },
        Edge::Bottom => RECT {
            top: area.bottom - height,
            ..area
        },
    }
}

/// Reserves a strip `thickness` logical pixels high (registering the window on
/// first use) and returns where the system put it.
pub fn reserve(surface: SurfaceHandle, edge: Edge, thickness: f32) -> Strip {
    let hwnd = surface.hwnd();
    let mut bar = data(hwnd);
    bar.uEdge = match edge {
        Edge::Top => ABE_TOP,
        Edge::Bottom => ABE_BOTTOM,
        Edge::Left => ABE_LEFT,
        Edge::Right => ABE_RIGHT,
    };
    // SAFETY: `APPBARDATA` is sized and initialised for every message.
    unsafe {
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let height = (thickness * scale).round() as i32;
        // The strip belongs to the monitor the window is on.
        let screen = surface
            .monitor()
            .map_or_else(RECT::default, |monitor| RECT {
                left: monitor.left,
                top: monitor.top,
                right: monitor.left + monitor.width,
                bottom: monitor.top + monitor.height,
            });

        // Does nothing if the window is registered already.
        SHAppBarMessage(ABM_NEW, &mut bar);
        bar.rc = strip_at(screen, edge, height);
        // The system moves the strip past other bars at this edge.
        SHAppBarMessage(ABM_QUERYPOS, &mut bar);
        bar.rc = match edge {
            Edge::Top => strip_at(
                RECT {
                    bottom: screen.bottom,
                    ..bar.rc
                },
                edge,
                height,
            ),
            Edge::Bottom => strip_at(
                RECT {
                    top: screen.top,
                    ..bar.rc
                },
                edge,
                height,
            ),
            Edge::Left => strip_at(
                RECT {
                    right: screen.right,
                    ..bar.rc
                },
                edge,
                height,
            ),
            Edge::Right => strip_at(
                RECT {
                    left: screen.left,
                    ..bar.rc
                },
                edge,
                height,
            ),
        };
        SHAppBarMessage(ABM_SETPOS, &mut bar);
        tracing::debug!(?edge, top = bar.rc.top, bottom = bar.rc.bottom, "reserved");

        Strip {
            x: bar.rc.left as f32 / scale,
            width: (bar.rc.right - bar.rc.left) as f32 / scale,
            top: bar.rc.top as f32 / scale,
            bottom: bar.rc.bottom as f32 / scale,
        }
    }
}

/// Gives the space back. Safe to call from any thread.
pub fn release(surface: SurfaceHandle) {
    let mut bar = data(surface.hwnd());
    // SAFETY: `APPBARDATA` is sized and initialised.
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut bar);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strip_hugs_its_edge() {
        let area = RECT {
            left: 0,
            top: 40,
            right: 1920,
            bottom: 1000,
        };
        let top = strip_at(area, Edge::Top, 30);
        assert_eq!((top.top, top.bottom), (40, 70));
        let bottom = strip_at(area, Edge::Bottom, 30);
        assert_eq!((bottom.top, bottom.bottom), (970, 1000));
        assert_eq!((bottom.left, bottom.right), (0, 1920));
        let left = strip_at(area, Edge::Left, 70);
        assert_eq!((left.left, left.right), (0, 70));
        assert_eq!((left.top, left.bottom), (40, 1000));
        let right = strip_at(area, Edge::Right, 70);
        assert_eq!((right.left, right.right), (1850, 1920));
    }
}
