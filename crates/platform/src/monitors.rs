//! The monitors, in physical pixels, and changes to them.

use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
use windows::core::BOOL;

/// How often the monitors are looked at for a change.
const POLL: Duration = Duration::from_secs(2);

const PRIMARY: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Monitor {
    /// The `HMONITOR`, which GPUI uses as its display id too.
    pub id: u64,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// Physical pixels per logical one.
    pub scale: f32,
    pub primary: bool,
}

impl Monitor {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        (self.left..self.left + self.width).contains(&x)
            && (self.top..self.top + self.height).contains(&y)
    }
}

/// The monitor a window is on, or nearest to.
pub(crate) fn of_window(window: HWND) -> Option<Monitor> {
    // SAFETY: a destroyed window gives the nearest monitor, which always exists.
    read(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) })
}

fn read(handle: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dpi, mut unused) = (0, 0);
    // SAFETY: valid out pointers; a vanished monitor fails.
    unsafe {
        if !GetMonitorInfoW(handle, &mut info).as_bool() {
            return None;
        }
        GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused).ok()?;
    }
    let area: RECT = info.rcMonitor;
    Some(Monitor {
        id: handle.0 as u64,
        left: area.left,
        top: area.top,
        width: area.right - area.left,
        height: area.bottom - area.top,
        scale: dpi as f32 / 96.0,
        primary: info.dwFlags & PRIMARY != 0,
    })
}

unsafe extern "system" fn collect(
    handle: HMONITOR,
    _context: HDC,
    _area: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the vector `all` passed in.
    let found = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
    found.extend(read(handle));
    true.into()
}

/// The primary monitor first, then the others from left to right.
fn order(monitors: &mut [Monitor]) {
    monitors.sort_by_key(|monitor| (!monitor.primary, monitor.left, monitor.top));
}

pub fn all() -> Vec<Monitor> {
    let mut found: Vec<Monitor> = Vec::new();
    // SAFETY: the callback only uses `found` during the call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM((&raw mut found) as isize));
    }
    order(&mut found);
    found
}

/// The monitor the pointer is on.
pub fn at_cursor() -> Option<Monitor> {
    let mut point = POINT::default();
    // SAFETY: a valid out pointer; the nearest monitor always exists.
    let handle = unsafe {
        GetCursorPos(&mut point).ok()?;
        MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST)
    };
    read(handle)
}

/// Reports every change of the monitors, their resolutions or scales. `publish`
/// runs on a background thread and returning `false` stops it.
pub fn watch(mut publish: impl FnMut() -> bool + Send + 'static) {
    let spawned = thread::Builder::new()
        .name("monitors".into())
        .spawn(move || {
            let mut last = all();
            loop {
                thread::sleep(POLL);
                let now = all();
                // None at all for a moment while the displays are switched.
                if now.is_empty() || now == last {
                    continue;
                }
                last = now;
                if !publish() {
                    return;
                }
            }
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot watch the monitors");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(left: i32, primary: bool) -> Monitor {
        Monitor {
            id: left as u64,
            left,
            top: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
            primary,
        }
    }

    #[test]
    fn the_primary_monitor_comes_first() {
        let mut monitors = [
            monitor(-1920, false),
            monitor(1920, false),
            monitor(0, true),
        ];
        order(&mut monitors);
        assert_eq!(monitors.map(|monitor| monitor.left), [0, -1920, 1920]);
    }

    #[test]
    fn a_point_belongs_to_one_monitor() {
        let left = monitor(0, true);
        assert!(left.contains(1919, 0));
        assert!(!left.contains(1920, 0));
    }

    #[test]
    fn this_computer_has_a_primary_monitor() {
        let monitors = all();
        assert!(monitors.first().is_some_and(|monitor| monitor.primary));
        assert!(at_cursor().is_some());
    }
}
