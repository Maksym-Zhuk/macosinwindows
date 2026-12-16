//! Windows virtual desktops: what there is and changing it.
//!
//! Changes go through `winvd`, which wraps an undocumented interface. All calls
//! are made on one thread, as that interface demands; its notifications only
//! post into the thread's channel. If a Windows update breaks the interface,
//! the state stays empty and the rest of the shell keeps working.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows058::Win32::Foundation::HWND as WinvdWindow;
use windows058::core::GUID as WinvdGuid;

use crate::window_ops;
use crate::windows_tracker::{self, WindowId};

/// Events are collected for this long before the desktops are read again.
const DEBOUNCE: Duration = Duration::from_millis(30);
/// Read even without events, in case one was missed or Explorer restarted.
const SAFETY_CHECK: Duration = Duration::from_secs(2);
/// Time for the switch to settle, after which Explorer no longer takes the
/// focus back.
const SWITCH_SETTLE: Duration = Duration::from_millis(150);
/// Time for the menu that asked for a switch to close. The focus it hands back
/// would otherwise arrive after the switch and pull the user back.
const MENU_CLOSE: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DesktopId(u128);

impl DesktopId {
    pub fn from_raw(raw: u128) -> Self {
        Self(raw)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopInfo {
    pub id: DesktopId,
    /// Empty unless the user named the desktop.
    pub name: String,
    pub wallpaper: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    /// In their order; empty while the desktops cannot be read.
    pub desktops: Vec<DesktopInfo>,
    /// Index of the desktop on screen.
    pub current: usize,
}

#[derive(Debug, Clone)]
enum Command {
    /// Something about the desktops may have changed.
    Changed,
    Ignore,
    Switch(DesktopId),
    Jump(DesktopId),
    Activate(DesktopId, WindowId),
    Create,
    Remove(DesktopId),
    Move(WindowId, DesktopId),
    Reorder(DesktopId, usize),
    Add,
}

impl From<winvd::DesktopEvent> for Command {
    fn from(event: winvd::DesktopEvent) -> Self {
        match event {
            // Which window is where is followed by the window tracker.
            winvd::DesktopEvent::WindowChanged(_) => Command::Ignore,
            _ => Command::Changed,
        }
    }
}

static COMMANDS: OnceLock<Sender<Command>> = OnceLock::new();

/// Starts the desktop thread. `publish` runs on it and returning `false` stops
/// the publishing. Only the first call has an effect.
pub fn start(publish: impl FnMut(State) -> bool + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    if COMMANDS.set(sender.clone()).is_err() {
        return;
    }
    let spawned = thread::Builder::new()
        .name("desktops".into())
        .spawn(move || run(sender, receiver, publish));
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot start the desktop watcher");
    }
}

fn post(command: Command) {
    if let Some(sender) = COMMANDS.get() {
        // Fails only while shutting down.
        let _ = sender.send(command);
    }
}

pub fn switch(desktop: DesktopId) {
    post(Command::Switch(desktop));
}

/// Like [`switch`], for when no menu asked for it: without the wait.
pub fn switch_now(desktop: DesktopId) {
    post(Command::Jump(desktop));
}

/// Goes to the desktop and focuses a window on it.
pub fn activate(desktop: DesktopId, window: WindowId) {
    post(Command::Activate(desktop, window));
}

/// Makes a new desktop and goes to it.
pub fn create() {
    post(Command::Create);
}

/// Makes a new desktop and stays where it is.
pub fn add() {
    post(Command::Add);
}

/// Closes a desktop; its windows move to a neighbouring one.
pub fn remove(desktop: DesktopId) {
    post(Command::Remove(desktop));
}

pub fn move_window(window: WindowId, desktop: DesktopId) {
    post(Command::Move(window, desktop));
}

/// Puts a desktop at another place in the list.
pub fn reorder(desktop: DesktopId, index: usize) {
    post(Command::Reorder(desktop, index));
}

fn guid(desktop: DesktopId) -> WinvdGuid {
    WinvdGuid::from_u128(desktop.0)
}

fn winvd_window(window: WindowId) -> WinvdWindow {
    WinvdWindow(window.hwnd().0)
}

/// Where the windows of a closed desktop go: the one before it, or the next
/// one for the first. The last desktop cannot be closed.
fn neighbor(desktops: &[DesktopInfo], removed: DesktopId) -> Option<DesktopId> {
    let index = desktops.iter().position(|desktop| desktop.id == removed)?;
    let other = if index == 0 { 1 } else { index - 1 };
    desktops.get(other).map(|desktop| desktop.id)
}

/// The wallpaper shared by desktops that have none of their own.
fn common_wallpaper() -> Option<PathBuf> {
    let mut buffer = [0u16; 512];
    // SAFETY: the length of the buffer is passed with it.
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buffer.len() as u32,
            Some(buffer.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    let length = buffer.iter().position(|&unit| unit == 0)?;
    wallpaper_path(String::from_utf16_lossy(&buffer[..length]))
}

fn wallpaper_path(path: String) -> Option<PathBuf> {
    (!path.is_empty()).then(|| path.into())
}

fn read() -> winvd::Result<State> {
    let current = DesktopId(winvd::get_current_desktop()?.get_id()?.to_u128());
    let mut desktops = Vec::new();
    let common = common_wallpaper();
    for desktop in winvd::get_desktops()? {
        desktops.push(DesktopInfo {
            id: DesktopId(desktop.get_id()?.to_u128()),
            name: desktop.get_name().unwrap_or_default(),
            wallpaper: desktop
                .get_wallpaper()
                .ok()
                .and_then(wallpaper_path)
                .or_else(|| common.clone()),
        });
    }
    let current = desktops
        .iter()
        .position(|desktop| desktop.id == current)
        .unwrap_or(0);
    Ok(State { desktops, current })
}

fn perform(command: Command, state: &State) -> winvd::Result<()> {
    match command {
        Command::Changed | Command::Ignore => Ok(()),
        Command::Switch(desktop) => {
            thread::sleep(MENU_CLOSE);
            winvd::switch_desktop(guid(desktop))?;
            settle_focus();
            Ok(())
        }
        // Handled in `run`, which announces the new desktop before waiting.
        Command::Jump(_) => Ok(()),
        Command::Activate(desktop, window) => {
            winvd::switch_desktop(guid(desktop))?;
            thread::sleep(SWITCH_SETTLE);
            window_ops::focus(window);
            // Taking the focus can fail; it must not stay on the desktop left.
            windows_tracker::focus_current_desktop();
            Ok(())
        }
        Command::Create => {
            let desktop = winvd::create_desktop()?;
            thread::sleep(MENU_CLOSE);
            winvd::switch_desktop(desktop)?;
            settle_focus();
            Ok(())
        }
        Command::Add => winvd::create_desktop().map(|_| ()),
        Command::Remove(desktop) => match neighbor(&state.desktops, desktop) {
            Some(fallback) => winvd::remove_desktop(guid(desktop), guid(fallback)),
            None => Ok(()),
        },
        Command::Reorder(desktop, index) => winvd::move_desktop(guid(desktop), index as u32),
        Command::Move(window, desktop) => {
            thread::sleep(MENU_CLOSE);
            winvd::move_window_to_desktop(guid(desktop), &winvd_window(window))?;
            settle_focus();
            Ok(())
        }
    }
}

/// Once the change has settled, takes the focus off a window that is no longer
/// on screen.
fn settle_focus() {
    thread::sleep(SWITCH_SETTLE);
    windows_tracker::focus_current_desktop();
}

/// Reads the desktops and publishes them if they are not what was published
/// last. False when the publishing is to stop.
fn refresh(
    state: &mut State,
    published: &mut Option<State>,
    failing: &mut bool,
    publish: &mut impl FnMut(State) -> bool,
) -> bool {
    match read() {
        Ok(read) => {
            *state = read;
            *failing = false;
        }
        Err(error) => {
            if !*failing {
                tracing::warn!(?error, "cannot read the virtual desktops");
            }
            *failing = true;
            *state = State::default();
        }
    }
    if published.as_ref() != Some(&*state) {
        if !publish(state.clone()) {
            return false;
        }
        *published = Some(state.clone());
    }
    true
}

fn run(
    sender: Sender<Command>,
    commands: Receiver<Command>,
    mut publish: impl FnMut(State) -> bool,
) {
    // SAFETY: this thread lives as long as the process.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

    // Kept for as long as the thread runs; dropping it stops the notifications.
    let _listener = winvd::listen_desktop_events::<Command, _>(sender)
        .inspect_err(|error| tracing::warn!(?error, "desktop changes will be seen late"));

    let mut state = State::default();
    let mut published = None;
    let mut failing = false;
    loop {
        if !refresh(&mut state, &mut published, &mut failing, &mut publish) {
            return;
        }

        let mut next = match commands.recv_timeout(SAFETY_CHECK) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        while let Some(command) = next {
            if let Command::Jump(desktop) = command {
                // Told at once, so that the slide on screen ends and the next
                // swipe is not left waiting for the focus to settle.
                match winvd::switch_desktop(guid(desktop)) {
                    Ok(()) => {
                        if !refresh(&mut state, &mut published, &mut failing, &mut publish) {
                            return;
                        }
                        settle_focus();
                    }
                    Err(error) => tracing::warn!(?error, ?command, "cannot change the desktops"),
                }
            } else if let Err(error) = perform(command.clone(), &state) {
                tracing::warn!(?error, ?command, "cannot change the desktops");
            }
            next = commands.recv_timeout(DEBOUNCE).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktops(ids: &[u128]) -> Vec<DesktopInfo> {
        ids.iter()
            .map(|&id| DesktopInfo {
                id: DesktopId(id),
                name: String::new(),
                wallpaper: None,
            })
            .collect()
    }

    #[test]
    fn windows_of_a_closed_desktop_go_to_a_neighbor() {
        let all = desktops(&[1, 2, 3]);
        assert_eq!(neighbor(&all, DesktopId(1)), Some(DesktopId(2)));
        assert_eq!(neighbor(&all, DesktopId(3)), Some(DesktopId(2)));
        assert_eq!(neighbor(&all, DesktopId(9)), None);
        assert_eq!(neighbor(&desktops(&[1]), DesktopId(1)), None);
    }

    // Only reads: nothing about the desktops is changed.
    #[test]
    fn there_is_a_current_desktop() {
        // SAFETY: COM stays initialised for the life of the test thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let state = read().expect("the desktops can be read on this build");
        assert!(state.current < state.desktops.len());
    }
}
