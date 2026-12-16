//! The global keys and what they do. One table lists every shortcut: the hook,
//! the settings, the list of shortcuts and the hints in the menus all read it.

use config::Config;
use gpui::{App, Global};
use platform::hotkeys::{Binding, Hotkey};

use crate::app_actions::{self, AppAction};
use crate::strings::Strings;
use crate::surfaces::Resources;
use crate::{launcher, notifications, overview, programs, quick_settings, search, switcher};

/// A shortcut the user can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Id {
    HideApp,
    Overview,
    AppWindows,
    DesktopLeft,
    DesktopRight,
    QuickSettings,
    Notifications,
    Search,
    CloseApp,
    ForceQuit,
    /// The modifiers of "go to desktop 1 to 9".
    DesktopNumber,
    MoveLeft,
    MoveRight,
    NewDesktop,
    CloseDesktop,
    Terminal,
    Tray,
    ShellSettings,
    Cheatsheet,
    Theme,
    Microphone,
    StayAwake,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Basic,
    Desktops,
    Programs,
    Panels,
}

impl Group {
    pub const ALL: [Group; 4] = [
        Group::Basic,
        Group::Desktops,
        Group::Programs,
        Group::Panels,
    ];

    pub fn name(self, text: &Strings) -> &'static str {
        match self {
            Group::Basic => text.group_basic,
            Group::Desktops => text.group_desktops,
            Group::Programs => text.group_programs,
            Group::Panels => text.group_panels,
        }
    }
}

pub struct Def {
    pub id: Id,
    pub group: Group,
    /// Off with the switch of the extended set.
    pub extended: bool,
    pub default: &'static str,
}

const fn def(id: Id, group: Group, extended: bool, default: &'static str) -> Def {
    Def {
        id,
        group,
        extended,
        default,
    }
}

/// Every shortcut. The first of two that clash wins, so the older ones stay
/// ahead of the newer.
pub const ALL: [Def; 22] = [
    def(Id::HideApp, Group::Basic, false, "Ctrl+Win+H"),
    def(Id::Overview, Group::Basic, false, "Win+Tab, Ctrl+Win+Up"),
    def(Id::AppWindows, Group::Basic, false, "Ctrl+Win+Down"),
    def(Id::Search, Group::Basic, false, "Alt+Space"),
    def(Id::QuickSettings, Group::Basic, false, "Win+A"),
    def(Id::Notifications, Group::Basic, false, "Win+N"),
    def(Id::DesktopLeft, Group::Desktops, false, "Ctrl+Win+Left"),
    def(Id::DesktopRight, Group::Desktops, false, "Ctrl+Win+Right"),
    def(Id::DesktopNumber, Group::Desktops, true, "Ctrl+Win"),
    def(Id::MoveLeft, Group::Desktops, true, "Ctrl+Win+Shift+Left"),
    def(Id::MoveRight, Group::Desktops, true, "Ctrl+Win+Shift+Right"),
    def(Id::NewDesktop, Group::Desktops, true, "Ctrl+Win+D"),
    def(Id::CloseDesktop, Group::Desktops, true, "Ctrl+Win+F4"),
    def(Id::CloseApp, Group::Programs, true, "Win+Q"),
    def(Id::ForceQuit, Group::Programs, true, "Win+Shift+Q"),
    def(Id::Terminal, Group::Programs, true, "Win+Enter"),
    def(Id::Tray, Group::Panels, true, "Win+B"),
    def(Id::ShellSettings, Group::Panels, true, "Ctrl+Win+Comma"),
    def(Id::Cheatsheet, Group::Panels, true, "Win+/"),
    def(Id::Theme, Group::Panels, true, ""),
    def(Id::Microphone, Group::Panels, true, ""),
    def(Id::StayAwake, Group::Panels, true, ""),
];

pub fn def_of(id: Id) -> &'static Def {
    ALL.iter()
        .find(|def| def.id == id)
        .expect("every shortcut is in the table")
}

/// The text of a shortcut in the config: one or several, separated by commas.
pub fn text(config: &Config, id: Id) -> &str {
    let keys = &config.hotkeys;
    match id {
        Id::HideApp => &keys.hide_app,
        Id::Overview => &keys.overview,
        Id::AppWindows => &keys.app_windows,
        Id::DesktopLeft => &keys.desktop_left,
        Id::DesktopRight => &keys.desktop_right,
        Id::QuickSettings => &keys.quick_settings,
        Id::Notifications => &keys.notifications,
        Id::Search => &keys.search,
        Id::CloseApp => &keys.close_app,
        Id::ForceQuit => &keys.force_quit,
        Id::DesktopNumber => &keys.desktop_number,
        Id::MoveLeft => &keys.move_left,
        Id::MoveRight => &keys.move_right,
        Id::NewDesktop => &keys.new_desktop,
        Id::CloseDesktop => &keys.close_desktop,
        Id::Terminal => &keys.terminal,
        Id::Tray => &keys.tray,
        Id::ShellSettings => &keys.shell_settings,
        Id::Cheatsheet => &keys.cheatsheet,
        Id::Theme => &keys.theme,
        Id::Microphone => &keys.microphone,
        Id::StayAwake => &keys.stay_awake,
    }
}

pub fn text_mut(config: &mut Config, id: Id) -> &mut String {
    let keys = &mut config.hotkeys;
    match id {
        Id::HideApp => &mut keys.hide_app,
        Id::Overview => &mut keys.overview,
        Id::AppWindows => &mut keys.app_windows,
        Id::DesktopLeft => &mut keys.desktop_left,
        Id::DesktopRight => &mut keys.desktop_right,
        Id::QuickSettings => &mut keys.quick_settings,
        Id::Notifications => &mut keys.notifications,
        Id::Search => &mut keys.search,
        Id::CloseApp => &mut keys.close_app,
        Id::ForceQuit => &mut keys.force_quit,
        Id::DesktopNumber => &mut keys.desktop_number,
        Id::MoveLeft => &mut keys.move_left,
        Id::MoveRight => &mut keys.move_right,
        Id::NewDesktop => &mut keys.new_desktop,
        Id::CloseDesktop => &mut keys.close_desktop,
        Id::Terminal => &mut keys.terminal,
        Id::Tray => &mut keys.tray,
        Id::ShellSettings => &mut keys.shell_settings,
        Id::Cheatsheet => &mut keys.cheatsheet,
        Id::Theme => &mut keys.theme,
        Id::Microphone => &mut keys.microphone,
        Id::StayAwake => &mut keys.stay_awake,
    }
}

pub fn label(id: Id, text: &Strings) -> &'static str {
    match id {
        Id::HideApp => text.hide,
        Id::Overview => text.overview,
        Id::AppWindows => text.app_windows,
        Id::DesktopLeft => text.desktop_left,
        Id::DesktopRight => text.desktop_right,
        Id::QuickSettings => text.quick_settings,
        Id::Notifications => text.notification_centre,
        Id::Search => text.page_search,
        Id::CloseApp => text.key_close_app,
        Id::ForceQuit => text.key_force_quit,
        Id::DesktopNumber => text.key_desktop_number,
        Id::MoveLeft => text.key_move_left,
        Id::MoveRight => text.key_move_right,
        Id::NewDesktop => text.key_new_desktop,
        Id::CloseDesktop => text.key_close_desktop,
        Id::Terminal => text.key_terminal,
        Id::Tray => text.key_tray,
        Id::ShellSettings => text.shell_settings,
        Id::Cheatsheet => text.key_cheatsheet,
        Id::Theme => text.key_theme,
        Id::Microphone => text.microphone,
        Id::StayAwake => text.stay_awake,
    }
}

/// Whether a shortcut works now.
pub fn active(config: &Config, id: Id) -> bool {
    !def_of(id).extended || config.hotkeys.extended
}

/// The shortcuts of an action as they are written, those that work now.
pub fn keys(config: &Config, id: Id) -> Vec<String> {
    if !active(config, id) {
        return Vec::new();
    }
    let text = text(config, id);
    if id == Id::DesktopNumber {
        return (!text.trim().is_empty())
            .then(|| format!("{}+1…9", text.trim()))
            .into_iter()
            .collect();
    }
    // The comma is written as a word in the file, where commas separate.
    config::shortcuts(text)
        .map(|shortcut| shortcut.replace("+Comma", "+,"))
        .collect()
}

/// The first shortcut of an action, to show beside a menu item.
pub fn hint(config: &Config, id: Id) -> Option<String> {
    keys(config, id).into_iter().next()
}

/// Puts a shortcut among those of an action.
pub fn add(config: &mut Config, id: Id, shortcut: &str) {
    let field = text_mut(config, id);
    if id == Id::DesktopNumber {
        *field = shortcut.to_owned();
        return;
    }
    let mut all: Vec<String> = config::shortcuts(field).map(str::to_owned).collect();
    if !all.iter().any(|known| known == shortcut) {
        all.push(shortcut.to_owned());
    }
    *field = all.join(", ");
}

/// Takes a shortcut from the action it belongs to.
pub fn remove(config: &mut Config, id: Id, shortcut: &str) {
    let field = text_mut(config, id);
    if id == Id::DesktopNumber {
        field.clear();
        return;
    }
    let all: Vec<&str> = config::shortcuts(field)
        .filter(|known| *known != shortcut)
        .collect();
    *field = all.join(", ");
}

/// Takes the shortcut away from an action, however it is written there.
pub fn remove_binding(config: &mut Config, id: Id, shortcut: Binding) {
    let field = text_mut(config, id);
    if id == Id::DesktopNumber {
        field.clear();
        return;
    }
    let all: Vec<&str> = config::shortcuts(field)
        .filter(|known| platform::hotkeys::parse(known) != Some(shortcut))
        .collect();
    *field = all.join(", ");
}

/// The action that already has this shortcut, if there is one.
pub fn taken_by(config: &Config, shortcut: Binding, except: Id) -> Option<Id> {
    ALL.iter()
        .filter(|def| def.id != except && active(config, def.id))
        .find(|def| {
            let text = text(config, def.id);
            if def.id == Id::DesktopNumber {
                return platform::hotkeys::parse_digits(text)
                    .into_iter()
                    .flatten()
                    .any(|known| known == shortcut);
            }
            config::shortcuts(text)
                .filter_map(platform::hotkeys::parse)
                .any(|known| known == shortcut)
        })
        .map(|def| def.id)
}

/// Combinations that Windows itself answers to, which this shell takes over
/// when they are given to an action.
const WINDOWS_KEYS: [&str; 24] = [
    "Win+E",
    "Win+D",
    "Win+R",
    "Win+L",
    "Win+V",
    "Win+I",
    "Win+S",
    "Win+X",
    "Win+P",
    "Win+K",
    "Win+M",
    "Win+T",
    "Win+U",
    "Win+G",
    "Win+H",
    "Win+Z",
    "Win+C",
    "Win+W",
    "Win+F",
    "Win+O",
    "Win+Tab",
    "Win+Space",
    "Win+Q",
    "Win+B",
];

/// Whether Windows answers to the shortcut itself.
pub fn windows_uses(shortcut: Binding) -> bool {
    WINDOWS_KEYS
        .iter()
        .filter_map(|text| platform::hotkeys::parse(text))
        .any(|known| known == shortcut)
}

/// What a key of the hook stands for: an action, and for the numbered
/// desktops the number.
type Target = (Id, Option<usize>);

/// The actions, in the order of the bindings the hook was given.
#[derive(Default)]
struct Actions(Vec<Target>);

impl Global for Actions {}

/// The configured shortcut, or `None` to leave it off.
fn binding(text: &str) -> Option<Binding> {
    let binding = platform::hotkeys::parse(text);
    if binding.is_none() {
        tracing::warn!(shortcut = text, "not a shortcut; it is turned off");
    }
    binding
}

fn bindings(config: &Config) -> (Vec<Target>, Vec<Option<Binding>>) {
    let mut targets = Vec::new();
    let mut keys = Vec::new();
    for def in &ALL {
        if !active(config, def.id) {
            continue;
        }
        let text = text(config, def.id);
        if def.id == Id::DesktopNumber {
            if text.trim().is_empty() {
                continue;
            }
            for (number, key) in platform::hotkeys::parse_digits(text)
                .into_iter()
                .enumerate()
            {
                targets.push((def.id, Some(number + 1)));
                keys.push(key);
            }
            continue;
        }
        for shortcut in config::shortcuts(text) {
            targets.push((def.id, None));
            keys.push(binding(shortcut));
        }
    }
    (targets, keys)
}

/// What is done with the shortcut the user presses.
type Recorded = Box<dyn FnOnce(Option<Binding>, &mut App)>;

/// Waits for the shortcut the user presses, once.
struct Recorder(Option<Recorded>);

impl Global for Recorder {}

/// The next shortcut pressed is not run but handed to `done` (`None` for
/// Escape). Ends by itself after that; [`stop_recording`] ends it earlier.
pub fn record(cx: &mut App, done: impl FnOnce(Option<Binding>, &mut App) + 'static) {
    cx.set_global(Recorder(Some(Box::new(done))));
    platform::hotkeys::record(true);
}

pub fn stop_recording(cx: &mut App) {
    platform::hotkeys::record(false);
    cx.set_global(Recorder(None));
}

/// Follows the global keys for as long as the application runs.
pub fn watch(config: &Config, cx: &mut App) {
    let (actions, keys) = bindings(config);
    cx.set_global(Actions(actions));
    cx.set_global(Recorder(None));

    let (sender, receiver) = async_channel::unbounded();
    platform::hotkeys::start(config.launcher.capture_win_key, keys, move |hotkey| {
        // Unbounded, so this never blocks.
        let _ = sender.try_send(hotkey);
    });
    cx.spawn(async move |cx| {
        while let Ok(hotkey) = receiver.recv().await {
            cx.update(|cx| match hotkey {
                Hotkey::Launcher => launcher::toggle(cx),
                Hotkey::EmergencyExit => cx.quit(),
                Hotkey::Binding(index) => {
                    if let Some(&target) = cx.global::<Actions>().0.get(index) {
                        perform(target, cx);
                    }
                }
                Hotkey::Recorded(binding) => {
                    let done = cx.global_mut::<Recorder>().0.take();
                    if let Some(done) = done {
                        done(binding, cx);
                    }
                }
            });
        }
    })
    .detach();
}

/// Takes over changed shortcuts without restarting the hook.
pub fn set(config: &Config, cx: &mut App) {
    let (actions, keys) = bindings(config);
    cx.set_global(Actions(actions));
    platform::hotkeys::set_bindings(config.launcher.capture_win_key, keys);
}

fn perform((id, number): Target, cx: &mut App) {
    let desktop = cx.global::<Resources>().desktop.clone();
    match id {
        Id::DesktopLeft => switcher::step(-1, cx),
        Id::DesktopRight => switcher::step(1, cx),
        Id::QuickSettings => quick_settings::toggle(cx),
        Id::Notifications => notifications::toggle(cx),
        Id::Search => search::toggle(cx),
        Id::Overview => overview::toggle(cx),
        Id::AppWindows => overview::toggle_program(&desktop, cx),
        Id::HideApp => {
            if let Some((key, _)) = programs::active_program(&desktop.read(cx).snapshot) {
                app_actions::perform(&desktop, AppAction::Hide, Some(&key), cx);
            }
        }
        Id::CloseApp => {
            if let Some((key, _)) = programs::active_program(&desktop.read(cx).snapshot) {
                app_actions::perform(&desktop, AppAction::Quit, Some(&key), cx);
            }
        }
        Id::ForceQuit => crate::force_quit::ask(cx),
        Id::DesktopNumber => {
            let state = &desktop.read(cx).desktops;
            if let Some(target) = number.and_then(|number| state.desktops.get(number - 1)) {
                platform::desktops::switch(target.id);
            }
        }
        Id::MoveLeft => move_window(-1, cx),
        Id::MoveRight => move_window(1, cx),
        Id::NewDesktop => platform::desktops::create(),
        Id::CloseDesktop => {
            let state = &desktop.read(cx).desktops;
            if state.desktops.len() > 1
                && let Some(current) = state.desktops.get(state.current)
            {
                platform::desktops::remove(current.id);
            }
        }
        Id::Terminal => open_terminal(cx),
        Id::Tray => crate::topbar::open_tray(cx),
        Id::ShellSettings => crate::settings::open(cx),
        Id::Cheatsheet => crate::cheatsheet::toggle(cx),
        Id::Theme => {
            let dark = platform::theme::system_theme().dark;
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = platform::theme::set_dark(!dark) {
                        tracing::warn!(%error, "cannot change the theme");
                    }
                })
                .detach();
        }
        Id::Microphone => {
            let status = cx.global::<Resources>().status.clone();
            if let Some(muted) = status.read(cx).status.microphone {
                platform::status::set_mic_muted(!muted);
            }
        }
        Id::StayAwake => platform::power::keep_awake(!platform::power::awake()),
    }
}

/// Takes the window in front to the neighbouring desktop and goes there.
fn move_window(step: i32, cx: &mut App) {
    let desktop = cx.global::<Resources>().desktop.clone();
    let desktop = desktop.read(cx);
    let (state, window) = (&desktop.desktops, desktop.snapshot.foreground);
    let target = state
        .current
        .checked_add_signed(step as isize)
        .and_then(|index| state.desktops.get(index));
    if let (Some(target), Some(window)) = (target, window) {
        platform::desktops::move_window(window, target.id);
        platform::desktops::activate(target.id, window);
    }
}

fn open_terminal(cx: &mut App) {
    cx.background_executor()
        .spawn(async {
            let terminal = config::AppTarget::Aumid {
                id: "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into(),
            };
            if platform::launch::launch(&terminal).is_ok() {
                return;
            }
            let shell = config::AppTarget::Path {
                path: platform::power::system_program(r"WindowsPowerShell\v1.0\powershell.exe"),
            };
            if let Err(error) = platform::launch::launch(&shell) {
                tracing::warn!(%error, "cannot open a terminal");
            }
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shortcut_is_in_the_table_once_and_has_a_name() {
        let mut seen = std::collections::HashSet::new();
        for def in &ALL {
            assert!(seen.insert(def.id), "{:?}", def.id);
            assert!(!label(def.id, crate::strings::get()).is_empty());
        }
        // The defaults of the table are those of the config.
        let config = Config::default();
        for def in &ALL {
            assert_eq!(text(&config, def.id), def.default, "{:?}", def.id);
        }
    }

    #[test]
    fn the_defaults_are_all_shortcuts_and_none_repeats() {
        let config = Config::default();
        let (targets, keys) = bindings(&config);
        assert_eq!(targets.len(), keys.len());
        assert!(keys.iter().all(Option::is_some));
        let mut seen = std::collections::HashSet::new();
        for key in keys.iter().flatten() {
            assert!(seen.insert(key.to_string()), "{key} is given twice");
        }
        // 9 desktops by number, and the others.
        assert!(
            targets
                .iter()
                .filter(|(id, _)| *id == Id::DesktopNumber)
                .count()
                == 9
        );
    }

    #[test]
    fn the_switch_turns_off_only_the_extended_set() {
        let mut config = Config::default();
        let all = bindings(&config).0.len();
        config.hotkeys.extended = false;
        let basic = bindings(&config).0;
        assert!(basic.len() < all);
        assert!(basic.iter().all(|(id, _)| !def_of(*id).extended));
        assert_eq!(hint(&config, Id::CloseApp), None);
        assert_eq!(hint(&config, Id::HideApp).as_deref(), Some("Ctrl+Win+H"));
    }

    #[test]
    fn shortcuts_are_added_and_taken_away() {
        let mut config = Config::default();
        add(&mut config, Id::Theme, "Ctrl+Alt+T");
        add(&mut config, Id::Theme, "Ctrl+Alt+T");
        assert_eq!(text(&config, Id::Theme), "Ctrl+Alt+T");
        add(&mut config, Id::Theme, "Ctrl+Alt+Y");
        assert_eq!(text(&config, Id::Theme), "Ctrl+Alt+T, Ctrl+Alt+Y");
        remove(&mut config, Id::Theme, "Ctrl+Alt+T");
        assert_eq!(text(&config, Id::Theme), "Ctrl+Alt+Y");
        remove(&mut config, Id::Overview, "Win+Tab");
        assert_eq!(text(&config, Id::Overview), "Ctrl+Win+Up");
        assert_eq!(keys(&config, Id::DesktopNumber), ["Ctrl+Win+1…9"]);
    }

    #[test]
    fn a_taken_shortcut_names_its_owner() {
        let config = Config::default();
        let overview = platform::hotkeys::parse("Win+Tab").expect("a shortcut");
        assert_eq!(taken_by(&config, overview, Id::Search), Some(Id::Overview));
        assert_eq!(taken_by(&config, overview, Id::Overview), None);
        let digit = platform::hotkeys::parse("Ctrl+Win+5").expect("a shortcut");
        assert_eq!(
            taken_by(&config, digit, Id::Search),
            Some(Id::DesktopNumber)
        );
        let free = platform::hotkeys::parse("Ctrl+Alt+F9").expect("a shortcut");
        assert_eq!(taken_by(&config, free, Id::Search), None);
        let windows = platform::hotkeys::parse("Win+E").expect("a shortcut");
        assert!(windows_uses(windows) && !windows_uses(free));
    }
}
