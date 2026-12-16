//! Watches the top-level application windows, like the system taskbar does.
//!
//! One thread owns the event hooks and a message loop; its callbacks only post
//! into a channel. A second thread rescans the windows after each burst of
//! events and publishes a [`Snapshot`] whenever something changed.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWM_CLOAKED_SHELL, DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CREATE,
    EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, EnumWindows, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE, GWL_STYLE,
    GetAncestor, GetForegroundWindow, GetMessageW, GetShellWindow, GetWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowTextW, IsIconic, IsWindowVisible, IsZoomed, MSG, OBJID_WINDOW,
    RegisterClassW, RegisterShellHookWindow, RegisterWindowMessageW, WINDOW_EX_STYLE, WINDOW_STYLE,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WNDCLASSW, WS_CAPTION, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, w};

use crate::desktops::DesktopId;
use crate::identity::{self, AppIdentity};
use crate::window_ops;

/// An opaque window handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowId(isize);

impl WindowId {
    pub fn from_raw(raw: isize) -> Self {
        Self(raw)
    }

    pub(crate) fn hwnd(self) -> HWND {
        HWND(self.0 as *mut _)
    }

    fn of(hwnd: HWND) -> Self {
        Self(hwnd.0 as isize)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
    pub app: AppIdentity,
    pub minimized: bool,
    /// The virtual desktop the window is on, where known.
    pub desktop: Option<DesktopId>,
    pub on_current_desktop: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// Most recently activated first.
    pub windows: Vec<WindowInfo>,
    /// The active application window; unchanged while the shell itself has focus.
    pub foreground: Option<WindowId>,
    /// Windows that flashed and were not activated since.
    pub attention: HashSet<WindowId>,
    /// The foreground window covers its whole monitor.
    pub fullscreen: bool,
}

enum Event {
    Changed,
    Flash(WindowId),
}

static EVENTS: OnceLock<Sender<Event>> = OnceLock::new();
static SHELL_HOOK: OnceLock<u32> = OnceLock::new();

/// Events are collected for this long before a rescan.
const DEBOUNCE: Duration = Duration::from_millis(30);
/// Rescan even without events, in case one was missed.
const SAFETY_RESCAN: Duration = Duration::from_secs(2);
const HSHELL_FLASH: usize = 0x8006;

/// Starts the watcher threads. `publish` runs on a background thread and
/// returning `false` stops the publishing. Only the first call has an effect.
pub fn start(publish: impl FnMut(Snapshot) -> bool + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    if EVENTS.set(sender).is_err() {
        return;
    }
    let spawned = thread::Builder::new()
        .name("window-hooks".into())
        .spawn(run_hooks)
        .and_then(|_| {
            thread::Builder::new()
                .name("window-tracker".into())
                .spawn(move || run_tracker(receiver, publish))
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot start the window tracker");
    }
}

/// Makes the tracker look again. The shell's own windows send no events.
pub fn refresh() {
    post(Event::Changed);
}

fn post(event: Event) {
    if let Some(sender) = EVENTS.get() {
        // Fails only while shutting down.
        let _ = sender.send(event);
    }
}

unsafe extern "system" fn on_win_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if hwnd.is_invalid() || object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    // Only the foreground window's position matters (full screen detection).
    // SAFETY: no preconditions.
    if event == EVENT_OBJECT_LOCATIONCHANGE && hwnd != unsafe { GetForegroundWindow() } {
        return;
    }
    post(Event::Changed);
}

unsafe extern "system" fn hook_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if SHELL_HOOK.get() == Some(&message) {
        if wparam.0 == HSHELL_FLASH {
            post(Event::Flash(WindowId(lparam.0)));
        }
        return LRESULT(0);
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn run_hooks() {
    // SAFETY: the callbacks are `'static` functions, and this thread pumps
    // messages for as long as the hooks exist (the life of the process).
    unsafe {
        let ranges = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ];
        for (first, last) in ranges {
            let hook = SetWinEventHook(
                first,
                last,
                None,
                Some(on_win_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if hook.is_invalid() {
                tracing::warn!(first, "cannot install a window event hook");
            }
        }

        if let Err(error) = create_shell_hook_window() {
            tracing::warn!(%error, "no flash notifications");
        }

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

/// A hidden top-level window that receives `SHELLHOOK` messages.
fn create_shell_hook_window() -> windows::core::Result<()> {
    // SAFETY: the class and window live as long as the process.
    unsafe {
        let _ = SHELL_HOOK.set(RegisterWindowMessageW(w!("SHELLHOOK")));
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(hook_window_proc),
            hInstance: instance.into(),
            lpszClassName: w!("macosinwindows.shell_hook"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        RegisterShellHookWindow(window).ok()
    }
}

fn run_tracker(events: Receiver<Event>, mut publish: impl FnMut(Snapshot) -> bool) {
    // AppUserModelIDs are read through COM.
    // SAFETY: this thread lives as long as the process.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };

    // SAFETY: COM was initialised above.
    let desktops: Option<IVirtualDesktopManager> =
        unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) }
            .inspect_err(|error| tracing::warn!(%error, "other desktops stay invisible"))
            .ok();

    let mut tracker = Tracker::default();
    let mut last = None;
    loop {
        let snapshot = tracker.scan(desktops.as_ref());
        if last.as_ref() != Some(&snapshot) {
            if !publish(snapshot.clone()) {
                return;
            }
            last = Some(snapshot);
        }

        let mut flashed = Vec::new();
        match events.recv_timeout(SAFETY_RESCAN) {
            Ok(event) => {
                let deadline = Instant::now() + DEBOUNCE;
                let mut next = Some(event);
                while let Some(event) = next {
                    if let Event::Flash(id) = event {
                        flashed.push(id);
                    }
                    let left = deadline.saturating_duration_since(Instant::now());
                    next = events.recv_timeout(left).ok();
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        tracker.attention.extend(flashed);
    }
}

#[derive(Default)]
struct Tracker {
    /// Window ids, most recently activated first.
    order: Vec<WindowId>,
    identities: HashMap<WindowId, AppIdentity>,
    foreground: Option<WindowId>,
    attention: HashSet<WindowId>,
}

impl Tracker {
    fn scan(&mut self, desktops: Option<&IVirtualDesktopManager>) -> Snapshot {
        let found = app_windows(desktops);
        let places: HashMap<WindowId, Place> = found.iter().copied().collect();
        let present: Vec<WindowId> = found.into_iter().map(|(id, _)| id).collect();
        let alive: HashSet<WindowId> = present.iter().copied().collect();
        self.order.retain(|id| alive.contains(id));
        self.identities.retain(|id, _| alive.contains(id));
        self.attention.retain(|id| alive.contains(id));
        // `EnumWindows` goes from the top of the Z order, a good first guess.
        for id in present {
            if !self.order.contains(&id) {
                self.order.push(id);
            }
        }

        // SAFETY: no preconditions.
        let active = unsafe { GetForegroundWindow() };
        let active_id = WindowId::of(active);
        if alive.contains(&active_id) {
            // The shell's own ordinary window, such as its settings, is a
            // program like any other.
            self.foreground = Some(active_id);
        } else if identity::process_id(active) != std::process::id() {
            // A dialog stands for the window that owns it.
            // SAFETY: a stale or null handle yields a null owner.
            let owner = WindowId::of(unsafe { GetAncestor(active, GA_ROOTOWNER) });
            self.foreground = alive.contains(&owner).then_some(owner);
        } else if self.foreground.is_some_and(|id| !alive.contains(&id)) {
            // One of the shell's panels is in front: the program that was
            // active before stays, unless it has gone.
            self.foreground = None;
        }
        if let Some(id) = self.foreground {
            self.attention.remove(&id);
            if let Some(position) = self.order.iter().position(|&other| other == id) {
                self.order[..=position].rotate_right(1);
            }
        }

        let windows = self
            .order
            .iter()
            .map(|&id| {
                let app = match self.identities.get(&id) {
                    Some(app) => app.clone(),
                    None => {
                        let app = identity::of_window(id.hwnd());
                        // A store frame may not have its content yet; ask again.
                        if app != AppIdentity::default() {
                            self.identities.insert(id, app.clone());
                        }
                        app
                    }
                };
                WindowInfo {
                    id,
                    title: title(id.hwnd()),
                    app,
                    // SAFETY: a stale handle just reports `false`.
                    minimized: unsafe { IsIconic(id.hwnd()) }.as_bool(),
                    desktop: places.get(&id).and_then(|place| place.desktop),
                    on_current_desktop: places.get(&id).is_none_or(|place| place.current),
                }
            })
            .collect();

        Snapshot {
            windows,
            foreground: self.foreground,
            attention: self.attention.clone(),
            fullscreen: is_fullscreen(active),
        }
    }
}

/// Where an application window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    desktop: Option<DesktopId>,
    current: bool,
}

/// `None` for a cloaked window that is not on another desktop, such as a
/// suspended store application.
fn place(cloaked: u32, desktop: Option<DesktopId>, on_current: bool) -> Option<Place> {
    if cloaked == 0 {
        return Some(Place {
            desktop,
            current: true,
        });
    }
    (cloaked == DWM_CLOAKED_SHELL && desktop.is_some() && !on_current).then_some(Place {
        desktop,
        current: false,
    })
}

struct Search<'a> {
    desktops: Option<&'a IVirtualDesktopManager>,
    found: Vec<(WindowId, Place)>,
}

fn app_windows(desktops: Option<&IVirtualDesktopManager>) -> Vec<(WindowId, Place)> {
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` points at the search that outlives the enumeration.
        let search = unsafe { &mut *(data.0 as *mut Search) };
        if let Some(place) = app_window(hwnd, search.desktops) {
            search.found.push((WindowId::of(hwnd), place));
        }
        true.into()
    }

    let mut search = Search {
        desktops,
        found: Vec::new(),
    };
    // SAFETY: the callback only runs during this call.
    let listed = unsafe { EnumWindows(Some(visit), LPARAM((&raw mut search) as isize)) };
    if let Err(error) = listed {
        tracing::warn!(%error, "cannot list windows");
    }
    search.found
}

/// A switch of desktops can leave the focus on a window of the one left behind,
/// where it would keep receiving keys. Gives it to the topmost window on screen,
/// or else to the desktop itself. COM must be initialised on the calling thread.
pub(crate) fn focus_current_desktop() {
    // SAFETY: the caller has initialised COM.
    let manager: windows::core::Result<IVirtualDesktopManager> =
        unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) };
    let Ok(manager) = manager else {
        return;
    };
    // SAFETY: a stale or missing window yields an error.
    let left_behind = unsafe { manager.IsWindowOnCurrentVirtualDesktop(GetForegroundWindow()) }
        .is_ok_and(|current| !current.as_bool());
    if !left_behind {
        return;
    }
    let top = app_windows(Some(&manager))
        .into_iter()
        // SAFETY: calls on a destroyed window fail harmlessly.
        .find(|(id, place)| place.current && !unsafe { IsIconic(id.hwnd()) }.as_bool())
        .map(|(id, _)| id)
        // SAFETY: no preconditions.
        .unwrap_or_else(|| WindowId::of(unsafe { GetShellWindow() }));
    window_ops::focus(top);
}

fn title(hwnd: HWND) -> String {
    let mut buffer = [0u16; 512];
    // SAFETY: the buffer length is passed along with the buffer.
    let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// Whether the system taskbar would show a button for this window, on this or
/// another desktop.
fn app_window(hwnd: HWND, desktops: Option<&IVirtualDesktopManager>) -> Option<Place> {
    let mut cloaked = 0u32;
    // SAFETY: every call tolerates a window that disappears meanwhile.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
        if !listed(style, owned) {
            return None;
        }
        let asked = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        if asked.is_err() {
            cloaked = 0;
        }
    }
    // The shell's own panels are tool windows and never listed above; its
    // ordinary windows, such as the settings, count like any program's.
    let shown = !title(hwnd).is_empty()
        && !matches!(
            identity::class_name(hwnd).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Windows.UI.Core.CoreWindow"
        );
    if !shown {
        return None;
    }
    // SAFETY: a stale handle yields an error.
    let desktop = desktops
        .and_then(|manager| unsafe { manager.GetWindowDesktopId(hwnd) }.ok())
        .map(|id| id.to_u128())
        .filter(|&id| id != 0)
        .map(DesktopId::from_raw);
    // SAFETY: as above.
    let on_current = desktops
        .and_then(|manager| unsafe { manager.IsWindowOnCurrentVirtualDesktop(hwnd) }.ok())
        .is_none_or(|current| current.as_bool());
    place(cloaked, desktop, on_current)
}

/// The style and ownership part of the taskbar rule.
fn listed(ex_style: u32, owned: bool) -> bool {
    if ex_style & WS_EX_APPWINDOW.0 != 0 {
        return true;
    }
    !owned && ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
}

fn is_fullscreen(hwnd: HWND) -> bool {
    // With no space reserved, a maximized window reaches past every edge of the
    // screen too; unlike a full screen one it keeps its title bar style.
    // SAFETY: a stale handle just reports zeroes.
    let maximized = unsafe {
        IsZoomed(hwnd).as_bool()
            && GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0
    };
    if maximized
        || hwnd.is_invalid()
        || matches!(identity::class_name(hwnd).as_str(), "Progman" | "WorkerW")
        || identity::process_id(hwnd) == std::process::id()
    {
        return false;
    }
    // SAFETY: the structures are sized and initialised.
    unsafe {
        let mut window = RECT::default();
        if GetWindowRect(hwnd, &mut window).is_err() {
            return false;
        }
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let handle = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(handle, &mut monitor).as_bool() {
            return false;
        }
        covers(window, monitor.rcMonitor)
    }
}

fn covers(window: RECT, monitor: RECT) -> bool {
    window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cloaked_window_counts_only_on_another_desktop() {
        let desktop = Some(DesktopId::from_raw(1));
        let here = place(0, desktop, true).map(|place| place.current);
        assert_eq!(here, Some(true));
        let there = place(DWM_CLOAKED_SHELL, desktop, false).map(|place| place.current);
        assert_eq!(there, Some(false));
        // A suspended store application.
        assert_eq!(place(DWM_CLOAKED_SHELL, desktop, true), None);
        assert_eq!(place(DWM_CLOAKED_SHELL, None, false), None);
        // Cloaked by the program itself.
        assert_eq!(place(1, desktop, false), None);
    }

    #[test]
    fn taskbar_rule() {
        assert!(listed(0, false));
        assert!(!listed(0, true));
        assert!(!listed(WS_EX_TOOLWINDOW.0, false));
        assert!(!listed(WS_EX_NOACTIVATE.0, false));
        assert!(listed(WS_EX_APPWINDOW.0 | WS_EX_TOOLWINDOW.0, true));
    }

    #[test]
    fn a_maximized_window_does_not_cover_the_monitor() {
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let maximized = RECT {
            left: -8,
            top: -8,
            right: 1928,
            bottom: 1040,
        };
        assert!(!covers(maximized, monitor));
        assert!(covers(monitor, monitor));
    }
}
