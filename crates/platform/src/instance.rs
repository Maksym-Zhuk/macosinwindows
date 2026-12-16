//! Keeps a second copy of the shell from starting.

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
    WaitForSingleObject,
};
use windows::core::w;

pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by `CreateMutexW` and is closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// `None` when another instance already runs.
pub fn acquire() -> Option<InstanceGuard> {
    // SAFETY: the name is a static wide string.
    unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\macosinwindows.shell")).ok()?;
        let guard = InstanceGuard(handle);
        (GetLastError() != ERROR_ALREADY_EXISTS).then_some(guard)
    }
}

const OPEN_REQUEST: windows::core::PCWSTR = w!("Local\\macosinwindows.shell.open");

/// Asks the running shell to open its settings: what starting a second copy
/// means. Returns whether there was one to ask.
pub fn request_open() -> bool {
    // SAFETY: the name is a static wide string; the handle is closed below.
    unsafe {
        let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, OPEN_REQUEST) else {
            return false;
        };
        let signalled = SetEvent(event).is_ok();
        let _ = CloseHandle(event);
        signalled
    }
}

/// Calls `act` on a background thread whenever a second copy was started.
/// Returning `false` from `act` stops the watching.
pub fn on_open_request(mut act: impl FnMut() -> bool + Send + 'static) {
    // SAFETY: the name is a static wide string. The handle lives as long as the
    // watching thread; it is passed as an integer because handles are not `Send`.
    let event = match unsafe { CreateEventW(None, false, false, OPEN_REQUEST) } {
        Ok(event) => event.0 as isize,
        Err(error) => {
            tracing::warn!(%error, "a second start will not open the settings");
            return;
        }
    };
    let spawned = std::thread::Builder::new()
        .name("instance".into())
        .spawn(move || {
            let event = HANDLE(event as *mut _);
            // SAFETY: the handle stays open for the life of the process.
            while unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
                if !act() {
                    break;
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "a second start will not open the settings");
    }
}
