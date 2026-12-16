//! Turns an ordinary GPUI popup window into a shell surface (dock, tooltip).

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, HWND_TOPMOST, IsWindowVisible, LWA_ALPHA, MA_NOACTIVATE, SW_HIDE,
    SW_SHOW, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WM_MOUSEACTIVATE, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WS_SYSMENU,
};
use windows::core::BOOL;

use crate::monitors::{self, Monitor};
use crate::windows_tracker::WindowId;

#[derive(Debug, thiserror::Error)]
pub enum SurfaceError {
    #[error("window has no Win32 handle")]
    NoHandle,
    #[error(transparent)]
    Windows(#[from] windows::core::Error),
}

const SUBCLASS_ID: usize = 1;

/// What a shell window is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Never takes the focus: the dock and tooltips.
    Panel,
    /// Like a panel, but square: a bar across the screen.
    Bar,
    /// Takes the focus as soon as it is created.
    Menu,
    /// Covers the screen and takes the focus when shown.
    Overlay,
    /// A menu that stays hidden: it takes the focus only when shown.
    HiddenMenu,
}

/// A window to be turned into a shell surface.
///
/// Changing styles or bounds sends messages straight back into the window
/// procedure, so [`SurfaceHandle::apply`] must run on the UI thread *after*
/// GPUI has finished the update that created the window.
#[derive(Debug, Clone, Copy)]
pub struct SurfaceHandle(isize);

impl SurfaceHandle {
    pub fn of(window: &impl HasWindowHandle) -> Result<Self, SurfaceError> {
        hwnd_of(window).map(|hwnd| Self(hwnd.0 as isize))
    }

    pub(crate) fn hwnd(self) -> HWND {
        HWND(self.0 as *mut _)
    }

    /// Tells windows apart.
    pub(crate) fn key(self) -> isize {
        self.0
    }

    /// Physical pixels per logical one on the window's monitor.
    pub fn scale(self) -> f32 {
        // SAFETY: a destroyed window reports 0.
        let dpi = unsafe { GetDpiForWindow(self.hwnd()) };
        if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
    }

    /// Draws the title bar and Mica of an ordinary window dark or light,
    /// whatever Windows itself is set to.
    pub fn set_dark(self, dark: bool) {
        let value = BOOL::from(dark);
        // SAFETY: a BOOL of the given size; a destroyed window fails harmlessly.
        let applied = unsafe {
            DwmSetWindowAttribute(
                self.hwnd(),
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const value).cast(),
                size_of_val(&value) as u32,
            )
        };
        if let Err(error) = applied {
            tracing::warn!(%error, "cannot set the window's dark mode");
        }
    }

    /// Takes the rounded corners, and the shadow DWM gives with them, off a
    /// window that draws its own shape.
    pub fn without_rounding(self) {
        let corner = DWMWCP_DONOTROUND;
        // SAFETY: a value of the given size; a destroyed window fails harmlessly.
        let applied = unsafe {
            DwmSetWindowAttribute(
                self.hwnd(),
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner).cast(),
                size_of_val(&corner) as u32,
            )
        };
        if let Err(error) = applied {
            tracing::debug!(%error, "cannot square a shell window");
        }
    }

    /// Shows or hides the window without activating it.
    pub fn set_visible(self, visible: bool) {
        let command = if visible { SW_SHOWNOACTIVATE } else { SW_HIDE };
        // SAFETY: a destroyed window fails harmlessly.
        unsafe {
            let _ = ShowWindow(self.hwnd(), command);
        }
    }

    /// Gives the window a new size, keeping its place. Logical pixels. Must not
    /// be called from inside a GPUI update.
    pub fn resize(self, width: f32, height: f32) {
        // SAFETY: a destroyed window fails harmlessly.
        unsafe {
            let scale = GetDpiForWindow(self.hwnd()) as f32 / 96.0;
            let resized = SetWindowPos(
                self.hwnd(),
                None,
                0,
                0,
                (width * scale).round() as i32,
                (height * scale).round() as i32,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if let Err(error) = resized {
                tracing::debug!(%error, "cannot resize a shell window");
            }
        }
    }

    /// Puts the window at a rectangle in logical pixels with one move, for a
    /// window that changes size as it animates. Must not be called from inside
    /// a GPUI update.
    pub fn reframe(self, x: f32, y: f32, width: f32, height: f32) {
        // SAFETY: a destroyed window fails harmlessly.
        unsafe {
            let scale = GetDpiForWindow(self.hwnd()) as f32 / 96.0;
            let framed = SetWindowPos(
                self.hwnd(),
                None,
                (x * scale).round() as i32,
                (y * scale).round() as i32,
                (width * scale).round() as i32,
                (height * scale).round() as i32,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if let Err(error) = framed {
                tracing::debug!(%error, "cannot reframe a shell window");
            }
        }
    }

    /// Moves the window, keeping its size. Logical pixels.
    pub fn move_to(self, x: f32, y: f32) {
        // SAFETY: a destroyed window fails harmlessly.
        unsafe {
            let scale = GetDpiForWindow(self.hwnd()) as f32 / 96.0;
            let moved = SetWindowPos(
                self.hwnd(),
                None,
                (x * scale).round() as i32,
                (y * scale).round() as i32,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if let Err(error) = moved {
                tracing::debug!(%error, "cannot move a shell window");
            }
        }
    }

    /// The window's top-left corner in logical pixels of the screen.
    pub fn origin(self) -> Option<(f32, f32)> {
        let mut rect = windows::Win32::Foundation::RECT::default();
        // SAFETY: a destroyed window fails and leaves the rectangle alone.
        unsafe {
            GetWindowRect(self.hwnd(), &mut rect).ok()?;
            let scale = GetDpiForWindow(self.hwnd()) as f32 / 96.0;
            (scale > 0.0).then(|| (rect.left as f32 / scale, rect.top as f32 / scale))
        }
    }

    /// How opaque the whole window is, blurred backdrop included: 1.0 takes the
    /// window out of the layered state again. Safe to call from any thread.
    pub fn set_alpha(self, alpha: f32) {
        let hwnd = self.hwnd();
        // SAFETY: a destroyed window fails harmlessly.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if alpha >= 1.0 {
                if style & WS_EX_LAYERED.0 != 0 {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (style & !WS_EX_LAYERED.0) as isize);
                }
                return;
            }
            if style & WS_EX_LAYERED.0 == 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (style | WS_EX_LAYERED.0) as isize);
            }
            let level = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
            if let Err(error) =
                SetLayeredWindowAttributes(hwnd, Default::default(), level, LWA_ALPHA)
            {
                tracing::debug!(%error, "cannot fade a shell window");
            }
        }
    }

    /// Lets clicks fall through the window, as it is on its way out.
    pub fn set_click_through(self, through: bool) {
        let hwnd = self.hwnd();
        // SAFETY: a destroyed window fails harmlessly.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let wanted = if through {
                style | WS_EX_TRANSPARENT.0
            } else {
                style & !WS_EX_TRANSPARENT.0
            };
            if wanted != style {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted as isize);
            }
        }
    }

    /// The monitor the window is on.
    pub fn monitor(self) -> Option<Monitor> {
        monitors::of_window(self.hwnd())
    }

    pub fn is_visible(self) -> bool {
        // SAFETY: a destroyed window is not visible.
        unsafe { IsWindowVisible(self.hwnd()) }.as_bool()
    }

    /// Puts the window at a rectangle in physical pixels, possibly on another
    /// monitor. Must not be called from inside a GPUI update.
    pub fn place(self, left: i32, top: i32, width: i32, height: i32) {
        // Arriving on a monitor with another scale makes GPUI resize the
        // window on the way, so the rectangle is set a second time.
        for _ in 0..2 {
            // SAFETY: a destroyed window fails harmlessly.
            let placed = unsafe {
                SetWindowPos(
                    self.hwnd(),
                    None,
                    left,
                    top,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            if let Err(error) = placed {
                tracing::debug!(%error, "cannot place a shell window");
            }
        }
    }

    /// The pointer position in the window's logical pixels of the screen; none
    /// while it is on another monitor.
    pub fn pointer(self) -> Option<(f32, f32)> {
        let mut point = POINT::default();
        // SAFETY: `point` is a valid out pointer.
        unsafe {
            GetCursorPos(&mut point).ok()?;
            if !self.monitor()?.contains(point.x, point.y) {
                return None;
            }
            let scale = GetDpiForWindow(self.hwnd()) as f32 / 96.0;
            (scale > 0.0).then(|| (point.x as f32 / scale, point.y as f32 / scale))
        }
    }

    /// Puts the window above the other topmost ones without activating it.
    pub fn raise(self) {
        // SAFETY: a destroyed window fails harmlessly.
        unsafe {
            let raised = SetWindowPos(
                self.hwnd(),
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            if let Err(error) = raised {
                tracing::debug!(%error, "cannot raise a shell window");
            }
        }
    }

    /// Shows the window and gives it the keyboard, even when the user's last
    /// input went to another program. Returns the window that had the focus.
    pub fn show_focused(self) -> Option<WindowId> {
        let hwnd = self.hwnd();
        // SAFETY: calls on a destroyed window fail harmlessly; an attached input
        // queue is detached before returning.
        unsafe {
            let previous = GetForegroundWindow();
            let _ = ShowWindow(hwnd, SW_SHOW);
            self.raise();
            if !SetForegroundWindow(hwnd).as_bool() {
                let other = GetWindowThreadProcessId(previous, None);
                let own = GetCurrentThreadId();
                let attached = other != 0 && AttachThreadInput(own, other, true).as_bool();
                if !SetForegroundWindow(hwnd).as_bool() {
                    tracing::warn!("cannot give the keyboard to a shell window");
                }
                if attached {
                    let _ = AttachThreadInput(own, other, false);
                }
            }
            (!previous.is_invalid() && previous != hwnd)
                .then(|| WindowId::from_raw(previous.0 as isize))
        }
    }

    /// Like [`SurfaceHandle::apply_menu`] for a window that covers the screen:
    /// square corners, and it is neither shown nor focused yet.
    pub fn apply_overlay(
        self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> Result<(), SurfaceError> {
        self.style(x, y, width, height, Kind::Overlay)
    }

    /// Makes the window topmost, hidden from Alt+Tab and the taskbar, never
    /// activated by clicks, rounded by DWM, and moves it to a rectangle given
    /// in logical pixels of its monitor. Only the primary monitor (origin 0,0)
    /// is supported for now.
    pub fn apply(self, x: f32, y: f32, width: f32, height: f32) -> Result<(), SurfaceError> {
        self.style(x, y, width, height, Kind::Panel)
    }

    /// Like [`SurfaceHandle::apply`], for a bar across the screen.
    pub fn apply_bar(self, x: f32, y: f32, width: f32, height: f32) -> Result<(), SurfaceError> {
        self.style(x, y, width, height, Kind::Bar)
    }

    /// Like [`SurfaceHandle::apply`], for a menu: it takes the keyboard focus, so
    /// that it can close when the focus moves elsewhere.
    pub fn apply_menu(self, x: f32, y: f32, width: f32, height: f32) -> Result<(), SurfaceError> {
        self.style(x, y, width, height, Kind::Menu)
    }

    /// Like [`SurfaceHandle::apply_menu`] for a window made ahead of time and
    /// kept hidden: the focus stays where it is.
    pub fn apply_hidden_menu(
        self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> Result<(), SurfaceError> {
        self.style(x, y, width, height, Kind::HiddenMenu)
    }

    fn style(
        self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        kind: Kind,
    ) -> Result<(), SurfaceError> {
        let hwnd = HWND(self.0 as *mut _);
        let focusable = !matches!(kind, Kind::Panel | Kind::Bar);

        // SAFETY: the calls fail harmlessly if the window is already destroyed,
        // and the caller runs on the thread that owns it.
        unsafe {
            let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            ex_style |= (WS_EX_TOOLWINDOW | WS_EX_TOPMOST).0;
            if focusable {
                ex_style &= !WS_EX_NOACTIVATE.0;
            } else {
                ex_style |= WS_EX_NOACTIVATE.0;
            }
            ex_style &= !WS_EX_APPWINDOW.0;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style as isize);
            // A captioned window has invisible resize borders that skew its position.
            let mut style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            style &= !(WS_CAPTION | WS_SYSMENU).0;
            style |= WS_POPUP.0;
            SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);

            // GPUI answers WM_MOUSEACTIVATE with MA_ACTIVATE, which would steal focus.
            if !focusable {
                SetWindowSubclass(hwnd, Some(no_activate_proc), SUBCLASS_ID, 0).ok()?;
            }

            let corner = if matches!(kind, Kind::Overlay | Kind::Bar) {
                DWMWCP_DONOTROUND
            } else {
                DWMWCP_ROUND
            };
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner).cast(),
                size_of_val(&corner) as u32,
            )?;

            let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
            let physical = |value: f32| (value * scale).round() as i32;
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                physical(x),
                physical(y),
                physical(width),
                physical(height),
                if kind == Kind::Menu {
                    SWP_FRAMECHANGED
                } else {
                    SWP_NOACTIVATE | SWP_FRAMECHANGED
                },
            )?;
            if kind == Kind::Menu {
                // Allowed because this process received the click that opened it.
                let _ = SetForegroundWindow(hwnd);
            }
        }
        Ok(())
    }
}

fn hwnd_of(window: &impl HasWindowHandle) -> Result<HWND, SurfaceError> {
    match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => Ok(HWND(handle.hwnd.get() as *mut _)),
        _ => Err(SurfaceError::NoHandle),
    }
}

unsafe extern "system" fn no_activate_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    // SAFETY: forwarding the unchanged message to the next subclass procedure.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
