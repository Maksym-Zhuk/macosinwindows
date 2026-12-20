//! Global keys: a lone press of the Windows key, the configured shortcuts and
//! the emergency exit.
//!
//! A low-level keyboard hook lives on its own thread. The callback only runs the
//! state machine and posts into a channel; a second thread does the rest.

use std::cell::RefCell;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE,
    VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT,
    VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PRIOR,
    VK_Q, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, MSG,
    SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
    WM_TIMER,
};

/// Windows drops a low-level hook that answers too slowly (a busy machine is
/// enough) without telling anyone, so the hook is put in again this often.
const REINSTALL_MS: u32 = 5_000;

/// Marks the keys the shell injects itself, so the hook lets them through.
const OWN_INPUT: usize = 0x6d61_6369;
/// An unassigned key code. Pressed between Win down and Win up it keeps the
/// system from opening its Start menu.
const MASK_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
/// How long the shell has to quit by itself after the emergency shortcut.
const EMERGENCY_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    /// The Windows key was pressed and released on its own.
    Launcher,
    /// A configured shortcut, by its place in the list given to [`start`].
    Binding(usize),
    /// Ctrl+Alt+Shift+Q: the shell must quit now.
    EmergencyExit,
    /// What was pressed while [`record`] was on; `None` for Escape.
    Recorded(Option<Binding>),
}

/// A shortcut: at least one modifier and one other key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    held: Modifiers,
    key: u16,
}

/// Keys that have names instead of a character, with the names they are
/// written by. The first name of a key is the one it is shown as.
const NAMED: [(&str, VIRTUAL_KEY); 25] = [
    ("Left", VK_LEFT),
    ("Right", VK_RIGHT),
    ("Up", VK_UP),
    ("Down", VK_DOWN),
    ("Tab", VK_TAB),
    ("Space", VK_SPACE),
    ("Enter", VK_RETURN),
    ("Backspace", VK_BACK),
    ("Delete", VK_DELETE),
    ("Insert", VK_INSERT),
    ("Home", VK_HOME),
    ("End", VK_END),
    ("PageUp", VK_PRIOR),
    ("PageDown", VK_NEXT),
    ("Esc", VK_ESCAPE),
    ("Comma", VK_OEM_COMMA),
    (",", VK_OEM_COMMA),
    (".", VK_OEM_PERIOD),
    ("/", VK_OEM_2),
    ("`", VK_OEM_3),
    (";", VK_OEM_1),
    ("-", VK_OEM_MINUS),
    ("Plus", VK_OEM_PLUS),
    ("Slash", VK_OEM_2),
    ("Minus", VK_OEM_MINUS),
];

/// The key named in a shortcut: a letter, a digit, a named key or F1 to F24.
fn key_code(name: &str) -> Option<u16> {
    if let Some((_, key)) = NAMED
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
    {
        return Some(key.0);
    }
    let mut characters = name.chars();
    let first = characters.next()?;
    if characters.as_str().is_empty() {
        // Letters and digits have their ASCII codes.
        return first
            .is_ascii_alphanumeric()
            .then(|| first.to_ascii_uppercase() as u16);
    }
    let number: u16 = name.strip_prefix('f')?.parse().ok()?;
    (1..=24).contains(&number).then(|| VK_F1.0 + number - 1)
}

/// How a key is written in a shortcut; `None` for one that has no name.
fn key_name(code: u16) -> Option<String> {
    if let Some((name, _)) = NAMED.iter().find(|(_, key)| key.0 == code) {
        return Some((*name).to_owned());
    }
    if (VK_F1.0..VK_F1.0 + 24).contains(&code) {
        return Some(format!("F{}", code - VK_F1.0 + 1));
    }
    let character = char::from_u32(u32::from(code))?;
    character
        .is_ascii_alphanumeric()
        .then(|| character.to_ascii_uppercase().to_string())
}

impl fmt::Display for Binding {
    /// As it is written in the config: "Ctrl+Win+H".
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let held = self.held;
        for (on, name) in [
            (held.ctrl, "Ctrl"),
            (held.alt, "Alt"),
            (held.shift, "Shift"),
            (held.win, "Win"),
        ] {
            if on {
                write!(out, "{name}+")?;
            }
        }
        write!(out, "{}", key_name(self.key).unwrap_or_default())
    }
}

/// The nine shortcuts that a modifier prefix such as "Ctrl+Win" makes with the
/// digits 1 to 9; empty when the prefix is not one.
pub fn parse_digits(prefix: &str) -> Vec<Option<Binding>> {
    (1..=9)
        .map(|digit| parse(&format!("{}+{digit}", prefix.trim())))
        .collect()
}

/// Reads a shortcut such as "Ctrl+Win+H". `None` if it is not one.
pub fn parse(text: &str) -> Option<Binding> {
    let mut held = Modifiers::default();
    let mut key = None;
    for part in text.split('+') {
        let part = part.trim().to_ascii_lowercase();
        match part.as_str() {
            "ctrl" => held.ctrl = true,
            "alt" => held.alt = true,
            "shift" => held.shift = true,
            "win" => held.win = true,
            name if key.is_none() => key = Some(key_code(name)?),
            _ => return None,
        }
    }
    // A key without a modifier would be taken from every program.
    let modified = held != Modifiers::default();
    key.filter(|_| modified).map(|key| Binding { held, key })
}

/// Modifiers held when a key event arrives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Modifiers {
    win: bool,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

#[derive(Debug, Clone, Copy)]
struct Key {
    code: u16,
    down: bool,
    /// The key was held before this event, so a key-down is an auto-repeat.
    already_down: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Pass,
    /// Swallow the key: it belongs to a shortcut already reported.
    Swallow,
    /// Swallow the key and report the shortcut. `mask` when Win or Alt is held,
    /// whose release alone would open a menu.
    Binding {
        index: usize,
        mask: bool,
    },
    /// Swallow this Win key release and replay it behind the mask key.
    LoneWin(u16),
    Emergency,
    /// Recording: swallow the key and report what was pressed.
    Recorded {
        binding: Option<Binding>,
        mask: bool,
    },
}

#[derive(Debug, Default)]
enum WinState {
    #[default]
    Idle,
    /// This Win key is held and nothing else happened since.
    Alone(u16),
    /// The Win key is part of a combination; its release means nothing.
    Combined,
}

#[derive(Debug, Default)]
struct Machine {
    capture_win: bool,
    win: WinState,
    bindings: Vec<Option<Binding>>,
    /// The key of a shortcut, swallowed until it is released.
    swallowed: Option<u16>,
    /// The next shortcut is not run but reported.
    recording: bool,
}

fn is_modifier(code: u16) -> bool {
    [VK_SHIFT.0, VK_CONTROL.0, VK_MENU.0, VK_LWIN.0, VK_RWIN.0].contains(&code)
        // The keys of the sides.
        || (0xA0..=0xA5).contains(&code)
}

impl Machine {
    fn binding(&self, code: u16, held: Modifiers) -> Option<usize> {
        self.bindings.iter().position(|binding| {
            binding.is_some_and(|binding| binding.key == code && binding.held == held)
        })
    }

    fn on_key(&mut self, key: Key, held: Modifiers) -> Verdict {
        let is_win = key.code == VK_LWIN.0 || key.code == VK_RWIN.0;
        if key.down && key.code == VK_Q.0 && held.ctrl && held.alt && held.shift {
            self.win = WinState::Combined;
            return Verdict::Emergency;
        }
        if self.swallowed == Some(key.code) {
            // Repeats and the release of a key the system never saw go down.
            if !key.down {
                self.swallowed = None;
            }
            return Verdict::Swallow;
        }
        if self.recording && key.down && !is_modifier(key.code) {
            let any = held != Modifiers::default();
            if key.code == VK_ESCAPE.0 && !any {
                self.swallowed = Some(key.code);
                return Verdict::Recorded {
                    binding: None,
                    mask: false,
                };
            }
            // A key with no modifier would be taken from every program.
            if any && key_name(key.code).is_some() {
                self.swallowed = Some(key.code);
                self.win = WinState::Combined;
                return Verdict::Recorded {
                    binding: Some(Binding {
                        held,
                        key: key.code,
                    }),
                    mask: held.win || held.alt,
                };
            }
        }
        if key.down
            && !is_win
            && !self.recording
            && let Some(index) = self.binding(key.code, held)
        {
            self.swallowed = Some(key.code);
            self.win = WinState::Combined;
            return Verdict::Binding {
                index,
                mask: held.win || held.alt,
            };
        }
        match (is_win, key.down) {
            (true, true) if !key.already_down => {
                // A second Win key, or a modifier already held, is a combination.
                let combined = matches!(self.win, WinState::Alone(other) if other != key.code)
                    || held.ctrl
                    || held.alt
                    || held.shift;
                self.win = if combined {
                    WinState::Combined
                } else {
                    WinState::Alone(key.code)
                };
            }
            (true, false) => {
                let lone = matches!(self.win, WinState::Alone(code) if code == key.code);
                self.win = WinState::Idle;
                if lone && self.capture_win {
                    return Verdict::LoneWin(key.code);
                }
            }
            (false, true) if matches!(self.win, WinState::Alone(_)) => {
                self.win = WinState::Combined;
            }
            _ => {}
        }
        Verdict::Pass
    }
}

enum Action {
    LoneWin(u16),
    Emergency,
    Binding {
        index: usize,
        mask: bool,
    },
    Recorded {
        binding: Option<Binding>,
        mask: bool,
    },
}

static RECORDING: AtomicBool = AtomicBool::new(false);

/// While on, the next shortcut pressed is reported as [`Hotkey::Recorded`]
/// instead of being run (and kept from the program in front). Escape alone
/// reports `None`. The emergency exit keeps working.
pub fn record(on: bool) {
    RECORDING.store(on, Ordering::SeqCst);
}

static ACTIONS: OnceLock<Sender<Action>> = OnceLock::new();

/// New settings waiting for the hook, which takes them with its next key.
static PENDING: Mutex<Option<(bool, Vec<Option<Binding>>)>> = Mutex::new(None);

/// Changes what [`start`] was given while the hook runs.
pub fn set_bindings(capture_win: bool, bindings: Vec<Option<Binding>>) {
    if let Ok(mut pending) = PENDING.lock() {
        *pending = Some((capture_win, bindings));
    }
}

/// Never waits: a change that is being written comes with a later key.
fn take_pending(machine: &mut Machine) {
    if let Ok(mut pending) = PENDING.try_lock()
        && let Some((capture_win, bindings)) = pending.take()
    {
        machine.capture_win = capture_win;
        machine.bindings = bindings;
    }
}

thread_local! {
    static MACHINE: RefCell<Machine> = RefCell::default();
}

/// Starts watching the keyboard. With `capture_win` a lone Win press reports
/// [`Hotkey::Launcher`] instead of opening the Start menu. `publish` runs on a
/// background thread and must not block. A shortcut in `bindings` that is `None`
/// is turned off. Only the first call has an effect.
pub fn start(
    capture_win: bool,
    bindings: Vec<Option<Binding>>,
    publish: impl FnMut(Hotkey) + Send + 'static,
) {
    let (sender, receiver) = mpsc::channel();
    if ACTIONS.set(sender).is_err() {
        return;
    }
    let spawned = thread::Builder::new()
        .name("keyboard-actions".into())
        .spawn(move || run_actions(receiver, publish))
        .and_then(|_| {
            thread::Builder::new()
                .name("keyboard-hook".into())
                .spawn(move || run_hook(capture_win, bindings))
        });
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot start the keyboard hook");
    }
}

fn run_hook(capture_win: bool, bindings: Vec<Option<Binding>>) {
    MACHINE.with_borrow_mut(|machine| {
        machine.capture_win = capture_win;
        machine.bindings = bindings;
    });
    // SAFETY: the hook procedure is a `'static` function, and this thread pumps
    // messages for as long as the hook is installed.
    unsafe {
        // A slow thread is what makes Windows drop the hook.
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let install = || {
            GetModuleHandleW(None).and_then(|module| {
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module.into()), 0)
            })
        };
        let mut hook: HHOOK = match install() {
            Ok(hook) => hook,
            Err(error) => {
                tracing::error!(%error, "cannot install the keyboard hook");
                return;
            }
        };
        SetTimer(None, 0, REINSTALL_MS, None);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message == WM_TIMER {
                // The new hook first, so no key falls in a gap.
                if let Ok(fresh) = install() {
                    let _ = UnhookWindowsHookEx(hook);
                    hook = fresh;
                }
                continue;
            }
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for `HC_ACTION` the parameter points at a `KBDLLHOOKSTRUCT`.
        let data = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if data.dwExtraInfo != OWN_INPUT {
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            // The asynchronous state is updated only after the hook returns.
            // SAFETY: no preconditions.
            let is_held = |key: u16| unsafe { GetAsyncKeyState(i32::from(key)) } < 0;
            let key = Key {
                code: data.vkCode as u16,
                down,
                already_down: is_held(data.vkCode as u16),
            };
            let held = Modifiers {
                win: is_held(VK_LWIN.0) || is_held(VK_RWIN.0),
                ctrl: is_held(VK_CONTROL.0),
                alt: is_held(VK_MENU.0),
                shift: is_held(VK_SHIFT.0),
            };
            let action = match MACHINE.with_borrow_mut(|machine| {
                take_pending(machine);
                machine.recording = RECORDING.load(Ordering::SeqCst);
                machine.on_key(key, held)
            }) {
                Verdict::Recorded { binding, mask } => Some(Action::Recorded { binding, mask }),
                Verdict::Pass => None,
                Verdict::LoneWin(code) => Some(Action::LoneWin(code)),
                Verdict::Emergency => Some(Action::Emergency),
                Verdict::Swallow => return LRESULT(1),
                Verdict::Binding { index, mask } => Some(Action::Binding { index, mask }),
            };
            if let Some(action) = action
                && let Some(sender) = ACTIONS.get()
                && sender.send(action).is_ok()
            {
                return LRESULT(1);
            }
        }
    }
    // SAFETY: passing the unchanged event on.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn run_actions(actions: Receiver<Action>, mut publish: impl FnMut(Hotkey)) {
    while let Ok(action) = actions.recv() {
        match action {
            Action::LoneWin(code) => {
                release_masked(VIRTUAL_KEY(code));
                publish(Hotkey::Launcher);
            }
            Action::Binding { index, mask } => {
                if mask {
                    // Or the release of Win would open the Start menu, and that
                    // of Alt the window's menu.
                    mask_win();
                }
                publish(Hotkey::Binding(index));
            }
            Action::Recorded { binding, mask } => {
                // The shortcut is the user's to set, not to run.
                RECORDING.store(false, Ordering::SeqCst);
                if mask {
                    mask_win();
                }
                publish(Hotkey::Recorded(binding));
            }
            Action::Emergency => {
                tracing::warn!("emergency exit requested");
                publish(Hotkey::EmergencyExit);
                thread::sleep(EMERGENCY_GRACE);
                // Still alive: the UI thread is stuck.
                crate::cleanup::run();
                std::process::exit(1);
            }
        }
    }
}

fn key_input(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                dwExtraInfo: OWN_INPUT,
                ..Default::default()
            },
        },
    }
}

fn send(inputs: &[INPUT]) {
    // SAFETY: the inputs are fully initialised and the size matches `INPUT`.
    unsafe {
        SendInput(inputs, size_of::<INPUT>() as i32);
    }
}

fn mask_win() {
    send(&[
        key_input(MASK_KEY, KEYBD_EVENT_FLAGS(0)),
        key_input(MASK_KEY, KEYEVENTF_KEYUP),
    ]);
}

/// Sends the mask key and then the release of the Win key that was swallowed.
/// Being the last to inject input also lets the shell take the focus.
fn release_masked(win: VIRTUAL_KEY) {
    mask_win();
    // The Win keys are extended keys.
    send(&[key_input(win, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: u16 = VK_LWIN.0;
    const NONE: Modifiers = Modifiers {
        win: false,
        ctrl: false,
        alt: false,
        shift: false,
    };

    fn machine() -> Machine {
        Machine {
            capture_win: true,
            ..Default::default()
        }
    }

    fn down(code: u16) -> Key {
        Key {
            code,
            down: true,
            already_down: false,
        }
    }

    fn up(code: u16) -> Key {
        Key {
            code,
            down: false,
            already_down: true,
        }
    }

    #[test]
    fn a_lone_win_press_is_captured() {
        let mut machine = machine();
        assert_eq!(machine.on_key(down(WIN), NONE), Verdict::Pass);
        let repeat = Key {
            already_down: true,
            ..down(WIN)
        };
        assert_eq!(machine.on_key(repeat, NONE), Verdict::Pass);
        assert_eq!(machine.on_key(up(WIN), NONE), Verdict::LoneWin(WIN));
    }

    #[test]
    fn combinations_pass_through() {
        let mut machine = machine();
        for code in [u16::from(b'E'), VK_SHIFT.0, VK_RWIN.0] {
            assert_eq!(machine.on_key(down(WIN), NONE), Verdict::Pass);
            assert_eq!(machine.on_key(down(code), NONE), Verdict::Pass);
            assert_eq!(machine.on_key(up(code), NONE), Verdict::Pass);
            assert_eq!(machine.on_key(up(WIN), NONE), Verdict::Pass);
        }
    }

    #[test]
    fn a_modifier_held_first_makes_a_combination() {
        let mut machine = machine();
        let shift = Modifiers {
            shift: true,
            ..NONE
        };
        assert_eq!(machine.on_key(down(WIN), shift), Verdict::Pass);
        assert_eq!(machine.on_key(up(WIN), shift), Verdict::Pass);
    }

    #[test]
    fn a_missed_release_does_not_break_the_next_press() {
        let mut machine = machine();
        machine.on_key(down(WIN), NONE);
        // Win+L: the releases happen on the lock screen and never arrive.
        machine.on_key(down(u16::from(b'L')), NONE);
        assert_eq!(machine.on_key(down(WIN), NONE), Verdict::Pass);
        assert_eq!(machine.on_key(up(WIN), NONE), Verdict::LoneWin(WIN));
    }

    #[test]
    fn without_capture_the_system_keeps_the_win_key() {
        let mut machine = Machine::default();
        machine.on_key(down(WIN), NONE);
        assert_eq!(machine.on_key(up(WIN), NONE), Verdict::Pass);
    }

    #[test]
    fn the_emergency_shortcut_needs_all_three_modifiers() {
        let mut machine = machine();
        let all = Modifiers {
            win: false,
            ctrl: true,
            alt: true,
            shift: true,
        };
        let two = Modifiers {
            shift: false,
            ..all
        };
        assert_eq!(machine.on_key(down(VK_Q.0), two), Verdict::Pass);
        assert_eq!(machine.on_key(down(VK_Q.0), all), Verdict::Emergency);
    }

    const CTRL_WIN: Modifiers = Modifiers {
        ctrl: true,
        win: true,
        ..NONE
    };

    fn bound() -> Machine {
        Machine {
            bindings: vec![None, parse("Ctrl+Win+H")],
            ..machine()
        }
    }

    #[test]
    fn shortcuts_are_read_in_any_order_and_case() {
        assert_eq!(parse("Ctrl+Win+H"), parse(" win + h + CTRL "));
        assert_eq!(
            parse("Alt+F4").map(|binding| binding.key),
            Some(VK_F1.0 + 3)
        );
        assert!(parse("Win+Left").is_some());
        assert_eq!(parse("Win+Tab").map(|binding| binding.key), Some(VK_TAB.0));
        for wrong in [
            "", "H", "Ctrl+Win", "Ctrl+H+J", "Ctrl+F25", "Ctrl+Foo", "Hyper+H",
        ] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_shortcut_is_reported_once_and_fully_swallowed() {
        let mut machine = bound();
        let h = u16::from(b'H');
        machine.on_key(down(WIN), NONE);
        assert_eq!(
            machine.on_key(down(h), CTRL_WIN),
            Verdict::Binding {
                index: 1,
                mask: true
            }
        );
        // The hook swallows the key, so repeats do not look like repeats.
        assert_eq!(machine.on_key(down(h), CTRL_WIN), Verdict::Swallow);
        assert_eq!(machine.on_key(up(h), CTRL_WIN), Verdict::Swallow);
        assert_eq!(machine.on_key(up(WIN), NONE), Verdict::Pass);
        assert_eq!(machine.on_key(down(h), NONE), Verdict::Pass);
    }

    #[test]
    fn named_keys_are_written_and_read_both_ways() {
        for text in [
            "Win+Enter",
            "Ctrl+Win+Comma",
            "Win+/",
            "Ctrl+Alt+Delete",
            "Ctrl+Win+F4",
            "Win+Q",
            "Shift+Win+Right",
        ] {
            let binding = parse(text).expect(text);
            assert_eq!(binding.to_string(), text);
        }
        assert_eq!(parse("Win+Comma"), parse("Win+,"));
        assert_eq!(
            parse("Ctrl+Win+Shift+Right").map(|b| b.to_string()),
            Some("Ctrl+Shift+Win+Right".to_owned())
        );
    }

    #[test]
    fn a_prefix_makes_nine_shortcuts_with_the_digits() {
        let all = parse_digits("Ctrl+Win");
        assert_eq!(all.len(), 9);
        assert_eq!(
            all.iter()
                .flatten()
                .map(Binding::to_string)
                .collect::<Vec<_>>()[0],
            "Ctrl+Win+1"
        );
        assert!(all.iter().all(Option::is_some));
        assert!(parse_digits("1").iter().all(Option::is_none));
        assert!(parse_digits("").iter().all(Option::is_none));
    }

    #[test]
    fn recording_reports_the_next_shortcut_and_runs_nothing() {
        let mut machine = Machine {
            recording: true,
            ..bound()
        };
        let h = u16::from(b'H');
        machine.on_key(down(WIN), NONE);
        // Not the bound shortcut running: it is reported, with the mask.
        let verdict = machine.on_key(down(h), CTRL_WIN);
        assert_eq!(
            verdict,
            Verdict::Recorded {
                binding: parse("Ctrl+Win+H"),
                mask: true
            }
        );
        assert_eq!(machine.on_key(up(h), CTRL_WIN), Verdict::Swallow);
    }

    #[test]
    fn recording_ignores_modifiers_alone_and_keys_without_any() {
        let mut machine = Machine {
            recording: true,
            ..machine()
        };
        assert_eq!(machine.on_key(down(VK_CONTROL.0), NONE), Verdict::Pass);
        assert_eq!(machine.on_key(down(u16::from(b'H')), NONE), Verdict::Pass);
    }

    #[test]
    fn escape_alone_cancels_a_recording_and_the_emergency_still_works() {
        let mut machine = Machine {
            recording: true,
            ..machine()
        };
        assert_eq!(
            machine.on_key(down(VK_ESCAPE.0), NONE),
            Verdict::Recorded {
                binding: None,
                mask: false
            }
        );
        let all = Modifiers {
            ctrl: true,
            alt: true,
            shift: true,
            ..NONE
        };
        assert_eq!(machine.on_key(down(VK_Q.0), all), Verdict::Emergency);
    }

    #[test]
    fn a_shortcut_with_alt_is_masked_too() {
        let mut machine = Machine {
            bindings: vec![parse("Alt+Space")],
            ..machine()
        };
        let alt = Modifiers { alt: true, ..NONE };
        assert_eq!(
            machine.on_key(down(VK_SPACE.0), alt),
            Verdict::Binding {
                index: 0,
                mask: true
            }
        );
    }

    #[test]
    fn a_shortcut_needs_exactly_its_modifiers() {
        let mut machine = bound();
        let h = u16::from(b'H');
        let ctrl = Modifiers { ctrl: true, ..NONE };
        let more = Modifiers {
            shift: true,
            ..CTRL_WIN
        };
        for held in [NONE, ctrl, more] {
            assert_eq!(machine.on_key(down(h), held), Verdict::Pass);
        }
    }
}
