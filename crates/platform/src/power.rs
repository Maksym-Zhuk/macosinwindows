//! Restart, shut down, sign out, lock and sleep. The caller confirms the ones
//! that end the session.

use std::io;
use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::process::Command;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, GetPwrCapabilities,
    SYSTEM_POWER_CAPABILITIES, SetSuspendState, SetThreadExecutionState,
};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, PostMessageW, SC_MONITORPOWER, WM_SYSCOMMAND,
};

/// Keeps a console window from flashing up.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Restart,
    Shutdown,
    SignOut,
}

/// The arguments of `shutdown.exe`. Never `/f`: programs may still ask to save.
fn arguments(action: Action) -> &'static [&'static str] {
    match action {
        Action::Restart => &["/r", "/t", "0"],
        Action::Shutdown => &["/s", "/t", "0"],
        Action::SignOut => &["/l"],
    }
}

/// A program of the Windows directory, not whatever the path finds first.
pub fn system_program(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(root).join("System32").join(name)
}

pub fn run(action: Action) -> io::Result<()> {
    Command::new(system_program("shutdown.exe"))
        .args(arguments(action))
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
}

pub fn lock() -> windows::core::Result<()> {
    // SAFETY: no preconditions.
    unsafe { LockWorkStation() }
}

static AWAKE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the computer is being kept awake.
pub fn awake() -> bool {
    AWAKE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Keeps the screen and the computer from sleeping, or lets them. It holds as
/// long as the calling thread lives, so call it from the UI thread; the
/// request ends with the shell.
pub fn keep_awake(on: bool) {
    let state = if on {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: no preconditions.
    unsafe {
        SetThreadExecutionState(state);
    }
    AWAKE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// What a second screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Projection {
    ThisScreen,
    Duplicate,
    Extend,
    SecondOnly,
}

/// Switches what the screens show, as Win+P does.
pub fn project(projection: Projection) {
    let switch = match projection {
        Projection::ThisScreen => "/internal",
        Projection::Duplicate => "/clone",
        Projection::Extend => "/extend",
        Projection::SecondOnly => "/external",
    };
    let started = Command::new(system_program("DisplaySwitch.exe"))
        .arg(switch)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(error) = started {
        tracing::warn!(%error, "cannot switch the screens");
    }
}

fn has_modern_standby() -> bool {
    let mut capabilities = SYSTEM_POWER_CAPABILITIES::default();
    // SAFETY: a valid out pointer.
    unsafe { GetPwrCapabilities(&mut capabilities) && capabilities.AoAc }
}

fn turn_display_off() -> windows::core::Result<()> {
    // SC_MONITORPOWER with 2 turns the display off.
    // SAFETY: posting never blocks on a hung window.
    unsafe {
        PostMessageW(
            Some(HWND_BROADCAST),
            WM_SYSCOMMAND,
            WPARAM(SC_MONITORPOWER as usize),
            LPARAM(2),
        )
    }
}

/// Puts the computer to sleep. With Modern Standby that means turning the
/// screen off, after which the system sleeps by itself.
pub fn sleep() {
    if has_modern_standby() {
        if let Err(error) = turn_display_off() {
            tracing::warn!(%error, "cannot sleep");
        }
        return;
    }
    // SAFETY: no preconditions; suspends, keeping wake events.
    if !unsafe { SetSuspendState(false, false, false) } {
        tracing::warn!("cannot sleep");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Only the arguments are checked: nothing here ends the session.
    #[test]
    fn each_action_has_its_switch_and_none_forces() {
        assert_eq!(arguments(Action::Restart)[0], "/r");
        assert_eq!(arguments(Action::Shutdown)[0], "/s");
        assert_eq!(arguments(Action::SignOut), ["/l"]);
        for action in [Action::Restart, Action::Shutdown, Action::SignOut] {
            assert!(!arguments(action).contains(&"/f"));
        }
    }
}
