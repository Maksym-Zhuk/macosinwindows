//! The tray of the notification area, kept by the shell.
//!
//! Programs put their icons there by sending `WM_COPYDATA` to the first window
//! of the class `Shell_TrayWnd`. The shell makes such a window of its own and
//! stands it above Explorer's: it reads what the programs say, **and passes
//! every message on to Explorer**, so that nothing works worse than before.
//! Nothing is written to the registry and nothing enters Explorer; when the
//! window is gone the programs talk to Explorer alone again.
//!
//! The messages are the undocumented ones the taskbar has always understood.
//! A message that is too short or does not look right is only passed on.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use image::RgbaImage;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowExW,
    GetMessageW, GetWindowThreadProcessId, HICON, HWND_BROADCAST, HWND_TOPMOST, IsWindow, MSG,
    PostMessageW, RegisterClassW, RegisterWindowMessageW, SMTO_ABORTIFHUNG, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SendMessageTimeoutW, SendNotifyMessageW, SetTimer,
    SetWindowPos, ShowWindow, TranslateMessage, WM_CLOSE, WM_COMMAND, WM_COPYDATA, WM_DESTROY,
    WM_TIMER, WM_USER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

/// How long Explorer may take to answer a message passed on to it.
const FORWARD_TIMEOUT: u32 = 1000;
/// How often the window is put back on top and dead programs are dropped.
const TICK: u32 = 1000;
const TIMER: usize = 1;

const MAGIC: u32 = 0x3475_3423;
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const NIF_STATE: u32 = 0x8;
const NIS_HIDDEN: u32 = 0x1;

// The messages of the mouse that a program is told about.
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_CONTEXTMENU: u32 = 0x007B;
const NIN_SELECT: u32 = WM_USER;
const VERSION_4: u32 = 4;

/// A program and the number it gave its icon.
pub type Key = (isize, u32);

/// An icon of a program that runs in the background.
#[derive(Debug, Clone)]
pub struct Icon {
    pub key: Key,
    pub tip: String,
    pub image: Option<Arc<RgbaImage>>,
    /// The file name of the program, in lower case.
    pub program: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Left,
    Double,
    Right,
    Middle,
}

/// What a program says about an icon.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Notify {
    hwnd: isize,
    id: u32,
    flags: u32,
    callback: u32,
    icon: isize,
    tip: Option<String>,
    /// `Some(true)` hides the icon, `Some(false)` shows it again.
    hidden: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    Add(Notify),
    Modify(Notify),
    Delete(Key),
    SetVersion(Key, u32),
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at + 4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// A handle as the 32 bits that it is sent in.
fn handle(value: u32) -> isize {
    value as i32 as isize
}

fn text(data: &[u8], at: usize, chars: usize) -> Option<String> {
    let bytes = data.get(at..at + chars * 2)?;
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// Reads the data of a `WM_COPYDATA` that carries a tray command. `None` for
/// anything that does not look like one.
fn parse(data: &[u8]) -> Option<Command> {
    if word(data, 0)? != MAGIC {
        return None;
    }
    let command = word(data, 4)?;
    // The structure of the icon follows the two words.
    let nid = 8;
    let hwnd = handle(word(data, nid + 4)?);
    let id = word(data, nid + 8)?;
    match command {
        NIM_ADD | NIM_MODIFY => {
            let flags = word(data, nid + 12)?;
            let callback = word(data, nid + 16)?;
            let icon = handle(word(data, nid + 20)?);
            let tip = (flags & NIF_TIP != 0)
                .then(|| text(data, nid + 24, 128))
                .flatten();
            let hidden = if flags & NIF_STATE != 0 {
                let (state, mask) = (word(data, nid + 280), word(data, nid + 284));
                match (state, mask) {
                    (Some(state), Some(mask)) if mask & NIS_HIDDEN != 0 => {
                        Some(state & NIS_HIDDEN != 0)
                    }
                    _ => None,
                }
            } else {
                None
            };
            let notify = Notify {
                hwnd,
                id,
                flags,
                callback,
                icon,
                tip,
                hidden,
            };
            Some(if command == NIM_ADD {
                Command::Add(notify)
            } else {
                Command::Modify(notify)
            })
        }
        NIM_DELETE => Some(Command::Delete((hwnd, id))),
        NIM_SETVERSION => Some(Command::SetVersion((hwnd, id), word(data, nid + 800)?)),
        _ => None,
    }
}

struct Entry {
    key: Key,
    callback: u32,
    version: u32,
    tip: String,
    hidden: bool,
    image: Option<Arc<RgbaImage>>,
    program: String,
}

type Publish = Box<dyn FnMut(Vec<Icon>) -> bool + Send>;

struct Shared {
    entries: Vec<Entry>,
    publish: Option<Publish>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    entries: Vec::new(),
    publish: None,
});
/// The window that stands in for the tray, 0 while there is none.
static OWN: AtomicIsize = AtomicIsize::new(0);
static RUNNING: AtomicBool = AtomicBool::new(false);

fn icons_of(entries: &[Entry]) -> Vec<Icon> {
    entries
        .iter()
        .filter(|entry| !entry.hidden)
        .map(|entry| Icon {
            key: entry.key,
            tip: entry.tip.clone(),
            image: entry.image.clone(),
            program: entry.program.clone(),
        })
        .collect()
}

/// Tells the shell what the tray holds now.
fn publish_now() {
    let (mut publish, icons) = {
        let Ok(mut shared) = SHARED.lock() else {
            return;
        };
        let icons = icons_of(&shared.entries);
        (shared.publish.take(), icons)
    };
    let Some(callback) = publish.as_mut() else {
        return;
    };
    let keep = callback(icons);
    if let Ok(mut shared) = SHARED.lock()
        && keep
        && shared.publish.is_none()
    {
        shared.publish = publish;
    }
}

fn program_of(hwnd: isize) -> String {
    crate::identity::of_window(HWND(hwnd as *mut _))
        .exe
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
        })
        .unwrap_or_default()
}

fn apply(command: Command) {
    {
        let Ok(mut shared) = SHARED.lock() else {
            return;
        };
        let entries = &mut shared.entries;
        match command {
            Command::Add(notify) | Command::Modify(notify) => {
                let key = (notify.hwnd, notify.id);
                let at = entries.iter().position(|entry| entry.key == key);
                let index = at.unwrap_or_else(|| {
                    entries.push(Entry {
                        key,
                        callback: 0,
                        version: 0,
                        tip: String::new(),
                        hidden: false,
                        image: None,
                        program: program_of(notify.hwnd),
                    });
                    entries.len() - 1
                });
                let entry = &mut entries[index];
                if notify.flags & NIF_MESSAGE != 0 {
                    entry.callback = notify.callback;
                }
                if notify.flags & NIF_ICON != 0 {
                    let icon = HICON(notify.icon as *mut _);
                    entry.image = crate::icons::hicon_image(icon).map(Arc::new);
                }
                if let Some(tip) = notify.tip {
                    entry.tip = tip;
                }
                if let Some(hidden) = notify.hidden {
                    entry.hidden = hidden;
                }
            }
            Command::Delete(key) => entries.retain(|entry| entry.key != key),
            Command::SetVersion(key, version) => {
                if let Some(entry) = entries.iter_mut().find(|entry| entry.key == key) {
                    entry.version = version;
                }
            }
        }
    }
    publish_now();
}

/// Whether a window belongs to this process.
pub fn is_own(window: HWND) -> bool {
    let mut pid = 0;
    // SAFETY: a stale window gives no process.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

/// The tray window of Explorer: the first one of the class that is not ours.
fn explorer_tray() -> Option<HWND> {
    let mut previous = None;
    // SAFETY: walking top-level windows by class has no preconditions.
    while let Ok(window) =
        unsafe { FindWindowExW(None, previous, w!("Shell_TrayWnd"), PCWSTR::null()) }
    {
        if !is_own(window) {
            return Some(window);
        }
        previous = Some(window);
    }
    None
}

/// Passes a message to Explorer's tray and returns what it answers.
fn forward(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let target = explorer_tray()?;
    let mut answer = 0usize;
    // SAFETY: the pointers of a `WM_COPYDATA` stay valid until we return; the
    // timeout keeps a stuck Explorer from stopping the programs.
    let sent = unsafe {
        SendMessageTimeoutW(
            target,
            message,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG,
            FORWARD_TIMEOUT,
            Some(&mut answer),
        )
    };
    (sent.0 != 0).then_some(LRESULT(answer as isize))
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_COPYDATA => {
            // SAFETY: for this message `lparam` points to the structure.
            let data = unsafe { (lparam.0 as *const COPYDATASTRUCT).as_ref() };
            if let Some(data) = data
                && data.dwData == 1
                && !data.lpData.is_null()
            {
                // SAFETY: the system hands over `cbData` readable bytes.
                let bytes = unsafe {
                    std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize)
                };
                if let Some(command) = parse(bytes) {
                    apply(command);
                }
            }
            // `TRUE`: the programs are told it worked when nobody can say.
            forward(message, wparam, lparam).unwrap_or(LRESULT(1))
        }
        // What programs send to the taskbar window besides icons.
        WM_COMMAND | 0x0400..=0x7FFF | 0xC000..=0xFFFF => {
            forward(message, wparam, lparam).unwrap_or(LRESULT(0))
        }
        WM_TIMER => {
            // SAFETY: the window is ours.
            unsafe {
                let _ = SetWindowPos(
                    window,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            drop_dead();
            LRESULT(0)
        }
        WM_DESTROY => {
            OWN.store(0, Ordering::SeqCst);
            // SAFETY: ends this thread's message loop.
            unsafe { windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: the default handling of a message of our window.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// Icons of programs that ended without saying so go.
fn drop_dead() {
    let changed = {
        let Ok(mut shared) = SHARED.lock() else {
            return;
        };
        let before = shared.entries.len();
        // SAFETY: a stale window is reported as gone.
        shared
            .entries
            .retain(|entry| unsafe { IsWindow(Some(HWND(entry.key.0 as *mut _))) }.as_bool());
        shared.entries.len() != before
    };
    if changed {
        publish_now();
    }
}

/// Starts keeping the tray. `publish` runs on the tray thread with the icons
/// whenever they change; returning `false` stops the publishing. Does nothing
/// when it is already started.
pub fn start(publish: impl FnMut(Vec<Icon>) -> bool + Send + 'static) {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Ok(mut shared) = SHARED.lock() {
        shared.publish = Some(Box::new(publish));
    }
    let spawned = thread::Builder::new().name("tray".into()).spawn(run);
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot start the tray");
        RUNNING.store(false, Ordering::SeqCst);
    }
}

fn run() {
    // SAFETY: the class and the window belong to this thread, which pumps
    // their messages until the window is destroyed.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            RUNNING.store(false, Ordering::SeqCst);
            return;
        };
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module.into(),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("Shell_TrayWnd"),
            w!(""),
            WS_POPUP,
            -32000,
            -32000,
            1,
            1,
            None,
            None,
            Some(module.into()),
            None,
        );
        let Ok(window) = window else {
            tracing::warn!("cannot make the tray window");
            RUNNING.store(false, Ordering::SeqCst);
            return;
        };
        OWN.store(window.0 as isize, Ordering::SeqCst);
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            window,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        SetTimer(Some(window), TIMER, TICK, None);
        // Programs put their icons again, now with us.
        let created = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SendNotifyMessageW(HWND_BROADCAST, created, WPARAM(0), LPARAM(0));

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    if let Ok(mut shared) = SHARED.lock() {
        shared.entries.clear();
        shared.publish = None;
    }
    RUNNING.store(false, Ordering::SeqCst);
}

/// Stops keeping the tray: programs go back to talking to Explorer alone.
pub fn stop() {
    let window = OWN.load(Ordering::SeqCst);
    if window != 0 {
        // SAFETY: posting to a stale window fails harmlessly.
        unsafe {
            let _ = PostMessageW(Some(HWND(window as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Where the pointer is, in physical pixels of the screen.
pub fn cursor() -> (i32, i32) {
    let mut point = windows::Win32::Foundation::POINT::default();
    // SAFETY: a valid out pointer.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point);
    }
    (point.x, point.y)
}

/// Whether the tray has been started, though its window may not be up yet.
pub fn started() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// Whether the window that stands in for the tray is up.
pub fn running() -> bool {
    OWN.load(Ordering::SeqCst) != 0
}

fn make_param(low: i32, high: i32) -> isize {
    ((low as u32 & 0xFFFF) | ((high as u32 & 0xFFFF) << 16)) as isize
}

/// The messages that tell a program of a click, and how.
fn messages(click: Click, version: u32) -> Vec<u32> {
    if version >= VERSION_4 {
        return match click {
            Click::Left | Click::Double | Click::Middle => vec![NIN_SELECT],
            Click::Right => vec![WM_CONTEXTMENU],
        };
    }
    match click {
        Click::Left => vec![WM_LBUTTONDOWN, WM_LBUTTONUP],
        Click::Double => vec![WM_LBUTTONDBLCLK],
        Click::Right => vec![WM_RBUTTONDOWN, WM_RBUTTONUP],
        Click::Middle => vec![WM_MBUTTONDOWN, WM_MBUTTONUP],
    }
}

/// Tells the program of an icon that it was clicked, at `at` on the screen in
/// physical pixels. A program that runs as administrator ignores it: Windows
/// does not let a program without those rights speak to it.
pub fn click(key: Key, click: Click, at: (i32, i32)) {
    let found = SHARED.lock().ok().and_then(|shared| {
        shared
            .entries
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| (entry.callback, entry.version))
    });
    let Some((callback, version)) = found else {
        return;
    };
    let window = HWND(key.0 as *mut _);
    let mut pid = 0;
    // SAFETY: a stale window gives no process and the messages go nowhere.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        // So that its menu may come to the front.
        let _ = AllowSetForegroundWindow(pid);
        for event in messages(click, version) {
            let (wparam, lparam) = if version >= VERSION_4 {
                (
                    WPARAM(make_param(at.0, at.1) as usize),
                    LPARAM(make_param(event as i32, key.1 as i32)),
                )
            } else {
                (WPARAM(key.1 as usize), LPARAM(event as isize))
            };
            let _ = SendNotifyMessageW(window, callback, wparam, lparam);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(data: &mut Vec<u8>, at: usize, value: u32) {
        if data.len() < at + 4 {
            data.resize(at + 4, 0);
        }
        data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn command(command: u32, hwnd: u32, id: u32, flags: u32) -> Vec<u8> {
        let mut data = Vec::new();
        put(&mut data, 0, MAGIC);
        put(&mut data, 4, command);
        put(&mut data, 8, 0x3A0);
        put(&mut data, 12, hwnd);
        put(&mut data, 16, id);
        put(&mut data, 20, flags);
        put(&mut data, 24, WM_USER + 1);
        put(&mut data, 28, 0x1234);
        data.resize(8 + 960, 0);
        data
    }

    fn tip(data: &mut [u8], text: &str) {
        for (index, unit) in text.encode_utf16().enumerate() {
            let at = 8 + 24 + index * 2;
            data[at..at + 2].copy_from_slice(&unit.to_le_bytes());
        }
    }

    #[test]
    fn an_added_icon_is_read_with_its_tip() {
        let mut data = command(NIM_ADD, 0x1000, 7, NIF_MESSAGE | NIF_ICON | NIF_TIP);
        tip(&mut data, "Telegram");
        let Some(Command::Add(notify)) = parse(&data) else {
            panic!("not an added icon");
        };
        assert_eq!((notify.hwnd, notify.id), (0x1000, 7));
        assert_eq!(notify.callback, WM_USER + 1);
        assert_eq!(notify.icon, 0x1234);
        assert_eq!(notify.tip.as_deref(), Some("Telegram"));
        assert_eq!(notify.hidden, None);
    }

    #[test]
    fn handles_keep_their_sign() {
        let data = command(NIM_MODIFY, 0xFFFF_FFF0, 1, NIF_ICON);
        let Some(Command::Modify(notify)) = parse(&data) else {
            panic!("not a change");
        };
        assert_eq!(notify.hwnd, -16);
    }

    #[test]
    fn hiding_needs_the_mask() {
        let mut data = command(NIM_MODIFY, 1, 1, NIF_STATE);
        put(&mut data, 8 + 280, NIS_HIDDEN);
        put(&mut data, 8 + 284, NIS_HIDDEN);
        let Some(Command::Modify(notify)) = parse(&data) else {
            panic!("not a change");
        };
        assert_eq!(notify.hidden, Some(true));
        put(&mut data, 8 + 284, 0);
        let Some(Command::Modify(notify)) = parse(&data) else {
            panic!("not a change");
        };
        assert_eq!(notify.hidden, None);
    }

    #[test]
    fn icons_are_deleted_and_versions_set() {
        let data = command(NIM_DELETE, 5, 9, 0);
        assert_eq!(parse(&data), Some(Command::Delete((5, 9))));
        let mut data = command(NIM_SETVERSION, 5, 9, 0);
        put(&mut data, 8 + 800, 4);
        assert_eq!(parse(&data), Some(Command::SetVersion((5, 9), 4)));
    }

    #[test]
    fn short_or_foreign_data_is_not_a_command() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[1, 2, 3]), None);
        let mut data = command(NIM_ADD, 1, 1, NIF_ICON);
        put(&mut data, 0, 0xDEAD_BEEF);
        assert_eq!(parse(&data), None);
        // Cut off in the middle of the fields.
        let data = command(NIM_ADD, 1, 1, NIF_ICON);
        assert_eq!(parse(&data[..20]), None);
        // A tip that does not fit is left out, not read past the end.
        let data = command(NIM_ADD, 1, 1, NIF_TIP);
        let Some(Command::Add(notify)) = parse(&data[..40]) else {
            panic!("a short but whole command");
        };
        assert_eq!(notify.tip, None);
    }

    #[test]
    fn a_click_is_told_the_way_the_version_asks() {
        assert_eq!(messages(Click::Left, 0), [WM_LBUTTONDOWN, WM_LBUTTONUP]);
        assert_eq!(messages(Click::Right, 3), [WM_RBUTTONDOWN, WM_RBUTTONUP]);
        assert_eq!(messages(Click::Left, 4), [NIN_SELECT]);
        assert_eq!(messages(Click::Right, 4), [WM_CONTEXTMENU]);
    }

    #[test]
    fn a_pair_of_numbers_makes_one_parameter() {
        assert_eq!(make_param(10, 20), 10 | (20 << 16));
        // Negative coordinates of a monitor on the left keep their low bits.
        assert_eq!(make_param(-1, 0) & 0xFFFF, 0xFFFF);
    }
}
