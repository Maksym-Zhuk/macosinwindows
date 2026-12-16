//! Shell configuration stored in `%APPDATA%\macosinwindows\config.toml`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("no user configuration directory")]
    NoConfigDir,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Parse(#[from] toml::de::Error),
    #[error(transparent)]
    Serialize(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: GeneralConfig,
    pub appearance: AppearanceConfig,
    pub search: SearchConfig,
    pub dock: DockConfig,
    pub launcher: LauncherConfig,
    pub topbar: TopBarConfig,
    pub quick_settings: QuickConfig,
    pub hotkeys: HotkeysConfig,
    pub gestures: GesturesConfig,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// Follow Windows' light or dark mode.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Uk,
    En,
    /// The language of Windows' own interface.
    System,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub language: Language,
    pub theme: ThemeChoice,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    /// The accent colour of Windows.
    #[default]
    System,
    Blue,
    Teal,
    Green,
    Orange,
    Red,
    Pink,
    Purple,
    Gray,
}

impl Accent {
    /// Every choice, in the order they are offered.
    pub const ALL: [Accent; 9] = [
        Accent::System,
        Accent::Blue,
        Accent::Teal,
        Accent::Green,
        Accent::Orange,
        Accent::Red,
        Accent::Pink,
        Accent::Purple,
        Accent::Gray,
    ];

    /// `0xRRGGBB`; `None` leaves the colour to Windows. These are the lighter
    /// shades of Fluent, which keep their contrast on dark panels too.
    pub fn color(self) -> Option<u32> {
        match self {
            Accent::System => None,
            Accent::Blue => Some(0x4CC2FF),
            Accent::Teal => Some(0x3CCFCF),
            Accent::Green => Some(0x6CCB5F),
            Accent::Orange => Some(0xFF9A3C),
            Accent::Red => Some(0xFF6B6B),
            Accent::Pink => Some(0xFF7EB6),
            Accent::Purple => Some(0xB4A0FF),
            Accent::Gray => Some(0xA8B0B8),
        }
    }
}

/// How much shows through the panels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Panels {
    Clear,
    #[default]
    Normal,
    Dense,
    Solid,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub accent: Accent,
    pub panels: Panels,
    /// How fast things move; off makes everything take its place at once.
    pub animations: Animations,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            accent: Accent::System,
            panels: Panels::Normal,
            animations: Animations::Normal,
        }
    }
}

/// How fast the shell's own animations play. Movement that follows the
/// fingers is not affected.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", from = "AnimationsRaw")]
pub enum Animations {
    Off,
    Fast,
    #[default]
    Normal,
    Slow,
}

impl Animations {
    /// What a duration is multiplied by; `None` when nothing is animated.
    pub fn factor(self) -> Option<f32> {
        match self {
            Animations::Off => None,
            Animations::Fast => Some(0.6),
            Animations::Normal => Some(1.0),
            Animations::Slow => Some(1.6),
        }
    }
}

/// What the file may say: the old switch, or the speed.
#[derive(Deserialize)]
#[serde(untagged)]
enum AnimationsRaw {
    Switch(bool),
    Speed(AnimationsName),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum AnimationsName {
    Off,
    Fast,
    Normal,
    Slow,
}

impl From<AnimationsRaw> for Animations {
    fn from(raw: AnimationsRaw) -> Self {
        match raw {
            AnimationsRaw::Switch(true) => Animations::Normal,
            AnimationsRaw::Switch(false) => Animations::Off,
            AnimationsRaw::Speed(AnimationsName::Off) => Animations::Off,
            AnimationsRaw::Speed(AnimationsName::Fast) => Animations::Fast,
            AnimationsRaw::Speed(AnimationsName::Normal) => Animations::Normal,
            AnimationsRaw::Speed(AnimationsName::Slow) => Animations::Slow,
        }
    }
}

/// How the date is written in the top bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DateStyle {
    /// Weekday, day and month.
    #[default]
    Short,
    /// The short date of the region.
    Numeric,
    Hidden,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClickActive {
    #[default]
    Minimize,
    Nothing,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClickMany {
    /// The next window of the program.
    #[default]
    Cycle,
    /// All windows of the program side by side.
    Windows,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sensitivity {
    Low,
    #[default]
    Normal,
    High,
}

impl Sensitivity {
    /// How much sooner than usual a gesture gets going.
    pub fn factor(self) -> f32 {
        match self {
            Sensitivity::Low => 0.7,
            Sensitivity::Normal => 1.0,
            Sensitivity::High => 1.4,
        }
    }
}

/// What a touchpad gesture does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GestureAction {
    Overview,
    AppWindows,
    Launcher,
    Search,
    QuickSettings,
    Notifications,
    ShowDesktop,
    /// The desktop beside this one: for the sideways swipes only.
    Desktops,
    None,
}

impl GestureAction {
    /// What a vertical swipe or a pinch can do.
    pub const GENERAL: [GestureAction; 8] = [
        GestureAction::Overview,
        GestureAction::AppWindows,
        GestureAction::Launcher,
        GestureAction::Search,
        GestureAction::QuickSettings,
        GestureAction::Notifications,
        GestureAction::ShowDesktop,
        GestureAction::None,
    ];
    /// What a sideways swipe can do.
    pub const SIDEWAYS: [GestureAction; 2] = [GestureAction::Desktops, GestureAction::None];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GestureActions {
    pub swipe3_up: GestureAction,
    pub swipe3_down: GestureAction,
    pub swipe4_up: GestureAction,
    pub swipe4_down: GestureAction,
    pub swipe3_sideways: GestureAction,
    pub swipe4_sideways: GestureAction,
    pub pinch: GestureAction,
    pub spread: GestureAction,
    pub edge_swipe: GestureAction,
}

impl Default for GestureActions {
    fn default() -> Self {
        Self {
            swipe3_up: GestureAction::Overview,
            swipe3_down: GestureAction::AppWindows,
            swipe4_up: GestureAction::None,
            swipe4_down: GestureAction::None,
            swipe3_sideways: GestureAction::Desktops,
            swipe4_sideways: GestureAction::Desktops,
            pinch: GestureAction::Launcher,
            spread: GestureAction::ShowDesktop,
            edge_swipe: GestureAction::Notifications,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchConfig {
    /// Look for files in the Windows Search index.
    pub files: bool,
    /// Where "search the web" goes; `{}` stands for the query.
    pub web_url: String,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            files: true,
            web_url: "https://www.google.com/search?q={}".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GesturesConfig {
    /// Follow the touchpad.
    pub enabled: bool,
    /// Warn while Windows' own gestures with several fingers are on.
    pub hint: bool,
    /// How far the fingers have to go.
    pub sensitivity: Sensitivity,
    pub actions: GestureActions,
}

impl Default for GesturesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hint: true,
            sensitivity: Sensitivity::Normal,
            actions: GestureActions::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    /// A lone press of the Windows key opens the launcher.
    pub capture_win_key: bool,
    /// Programs in a row; 0 follows the width of the screen.
    pub columns: u32,
    /// Size of the icons, in pixels.
    pub icon_size: u32,
    /// Absent until the first run of the launcher, which copies the dock's pins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<Vec<PinnedApp>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TopBarConfig {
    /// Show the status bar at the top of the screen.
    pub enabled: bool,
    /// Hide until the pointer touches the top edge; no space is reserved.
    pub auto_hide: bool,
    /// What the right side shows.
    pub layout: bool,
    pub network: bool,
    pub volume: bool,
    pub battery: bool,
    pub quick_settings: bool,
    pub date: DateStyle,
    /// Seconds in the clock.
    pub seconds: bool,
    /// The icons of programs that run in the background, folded into one arrow.
    pub tray: bool,
    /// Programs (by file name, lower case) whose icon stands in the bar itself.
    pub tray_shown: Vec<String>,
    /// When the Bluetooth indicator is in the bar.
    pub bluetooth: Indicator,
}

/// When an indicator of the shell stands in the bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Indicator {
    /// Only while there is something to see.
    #[default]
    Auto,
    Always,
    Never,
}

/// What a tile of the quick settings does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileKind {
    Wifi,
    Bluetooth,
    /// Windows' dark or light mode.
    Theme,
    Microphone,
    Screenshot,
    /// Keeps the screen and the computer from sleeping.
    Awake,
    /// What a second screen shows.
    Project,
    // These only lead to a page of Windows' settings, which has the switch.
    Quiet,
    NightLight,
    BatterySaver,
}

impl TileKind {
    pub const ALL: [TileKind; 10] = [
        TileKind::Wifi,
        TileKind::Bluetooth,
        TileKind::Theme,
        TileKind::Microphone,
        TileKind::Screenshot,
        TileKind::Awake,
        TileKind::Project,
        TileKind::Quiet,
        TileKind::NightLight,
        TileKind::BatterySaver,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tile {
    pub kind: TileKind,
    /// Takes two columns and shows its name and state.
    #[serde(default)]
    pub wide: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickConfig {
    /// In the order they stand in the panel.
    pub tiles: Vec<Tile>,
}

impl Default for QuickConfig {
    fn default() -> Self {
        let tile = |kind, wide| Tile { kind, wide };
        Self {
            tiles: vec![
                tile(TileKind::Wifi, true),
                tile(TileKind::Bluetooth, true),
                tile(TileKind::Theme, false),
                tile(TileKind::Microphone, false),
                tile(TileKind::Screenshot, false),
                tile(TileKind::Awake, false),
            ],
        }
    }
}

impl QuickConfig {
    /// The tiles with each kind only once: a file may repeat one.
    pub fn unique(&self) -> Vec<Tile> {
        let mut seen = HashSet::new();
        self.tiles
            .iter()
            .copied()
            .filter(|tile| seen.insert(tile.kind))
            .collect()
    }
}

/// Global shortcuts such as "Ctrl+Win+H"; an empty string turns one off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeysConfig {
    /// Minimize the windows of the active program.
    pub hide_app: String,
    /// The windows of the desktop side by side.
    pub overview: String,
    /// The same for the windows of the active program.
    pub app_windows: String,
    /// The quick settings panel. Empty leaves Win+A to Windows.
    pub quick_settings: String,
    /// The notification centre. Empty leaves Win+N to Windows.
    pub notifications: String,
    /// The search field. Empty leaves Alt+Space to the window's menu.
    pub search: String,
    /// Slide to the desktop on the left or right. Empty leaves the keys to
    /// Windows.
    pub desktop_left: String,
    pub desktop_right: String,
    /// The shortcuts below are on only while this is.
    pub extended: bool,
    /// Close all windows of the active program.
    pub close_app: String,
    /// End the active program, after asking.
    pub force_quit: String,
    /// The modifiers that, with a digit 1 to 9, go to that desktop.
    pub desktop_number: String,
    /// Move the active window to the next desktop and go with it.
    pub move_left: String,
    pub move_right: String,
    pub new_desktop: String,
    pub close_desktop: String,
    pub terminal: String,
    /// The popup of the tray icons.
    pub tray: String,
    pub shell_settings: String,
    /// The list of all shortcuts.
    pub cheatsheet: String,
    /// No key until the user gives one.
    pub theme: String,
    pub microphone: String,
    pub stay_awake: String,
}

/// The shortcuts listed in one value, separated by commas. An empty value
/// lists none.
pub fn shortcuts(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(',')
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            hide_app: "Ctrl+Win+H".into(),
            overview: "Win+Tab, Ctrl+Win+Up".into(),
            app_windows: "Ctrl+Win+Down".into(),
            quick_settings: "Win+A".into(),
            notifications: "Win+N".into(),
            search: "Alt+Space".into(),
            desktop_left: "Ctrl+Win+Left".into(),
            desktop_right: "Ctrl+Win+Right".into(),
            extended: true,
            close_app: "Win+Q".into(),
            force_quit: "Win+Shift+Q".into(),
            desktop_number: "Ctrl+Win".into(),
            move_left: "Ctrl+Win+Shift+Left".into(),
            move_right: "Ctrl+Win+Shift+Right".into(),
            new_desktop: "Ctrl+Win+D".into(),
            close_desktop: "Ctrl+Win+F4".into(),
            terminal: "Win+Enter".into(),
            tray: "Win+B".into(),
            shell_settings: "Ctrl+Win+Comma".into(),
            cheatsheet: "Win+/".into(),
            theme: String::new(),
            microphone: String::new(),
            stay_awake: String::new(),
        }
    }
}

impl Default for TopBarConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_hide: false,
            layout: true,
            network: true,
            volume: true,
            battery: true,
            quick_settings: true,
            date: DateStyle::Short,
            seconds: false,
            tray: true,
            tray_shown: Vec::new(),
            bluetooth: Indicator::Auto,
        }
    }
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            capture_win_key: true,
            columns: 0,
            icon_size: 48,
            pinned: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockConfig {
    pub icon_size: f32,
    pub slot_size: f32,
    pub margin: f32,
    /// Hide until the pointer touches the bottom edge; no space is reserved.
    pub auto_hide: bool,
    /// Hide the system taskbar while the shell runs.
    pub replace_taskbar: bool,
    /// The monitor the dock is on: 1 is the primary one, the others follow from
    /// left to right.
    pub monitor: u32,
    /// The screen edge the dock stands at.
    pub position: DockPosition,
    /// Live pictures of a program's windows over its icon.
    pub thumbnails: bool,
    /// Icons under the pointer grow.
    pub magnification: bool,
    /// How large the icon right under the pointer gets, in pixels.
    pub magnified_size: f32,
    /// Time the icons take to grow or shrink, in milliseconds.
    pub magnify_ms: u32,
    /// The Recycle Bin at the end of the dock.
    pub show_bin: bool,
    /// The name of a program over its icon.
    pub tooltips: bool,
    /// Time the pointer rests on an icon before the name appears.
    pub tooltip_delay_ms: u32,
    /// A click on the active program that has one window.
    pub click_active: ClickActive,
    /// A click on the active program that has several windows.
    pub click_many: ClickMany,
    /// Programs, separators and folders, in the order they stand.
    pub pinned: Vec<DockItem>,
}

impl DockConfig {
    /// Every pinned program, those in folders too.
    pub fn programs(&self) -> Vec<PinnedApp> {
        self.pinned.iter().flat_map(DockItem::programs).collect()
    }
}

/// Where the dock stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockPosition {
    #[default]
    Bottom,
    Left,
    Right,
}

/// One thing the dock keeps in place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "DockItemRaw", into = "DockItemRaw")]
pub enum DockItem {
    App(PinnedApp),
    /// A line between groups of icons.
    Separator,
    Folder(DockFolder),
}

/// Programs grouped under one icon.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DockFolder {
    pub name: String,
    pub apps: Vec<PinnedApp>,
}

impl DockItem {
    /// The programs this item stands for.
    pub fn programs(&self) -> Vec<PinnedApp> {
        match self {
            DockItem::App(app) => vec![app.clone()],
            DockItem::Separator => Vec::new(),
            DockItem::Folder(folder) => folder.apps.clone(),
        }
    }
}

/// How an item is written in the file: a program as before, the others by
/// their `kind`.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum DockItemRaw {
    Separator {
        kind: SeparatorKind,
    },
    Folder {
        kind: FolderKind,
        #[serde(default)]
        name: String,
        #[serde(default)]
        apps: Vec<PinnedApp>,
    },
    App(PinnedApp),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SeparatorKind {
    Separator,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum FolderKind {
    Folder,
}

impl From<DockItemRaw> for DockItem {
    fn from(raw: DockItemRaw) -> Self {
        match raw {
            DockItemRaw::Separator { .. } => DockItem::Separator,
            DockItemRaw::Folder { name, apps, .. } => DockItem::Folder(DockFolder { name, apps }),
            DockItemRaw::App(app) => DockItem::App(app),
        }
    }
}

impl From<DockItem> for DockItemRaw {
    fn from(item: DockItem) -> Self {
        match item {
            DockItem::App(app) => DockItemRaw::App(app),
            DockItem::Separator => DockItemRaw::Separator {
                kind: SeparatorKind::Separator,
            },
            DockItem::Folder(folder) => DockItemRaw::Folder {
                kind: FolderKind::Folder,
                name: folder.name,
                apps: folder.apps,
            },
        }
    }
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            icon_size: 32.0,
            slot_size: 44.0,
            margin: 8.0,
            auto_hide: false,
            replace_taskbar: false,
            monitor: 1,
            position: DockPosition::Bottom,
            thumbnails: true,
            magnification: false,
            magnified_size: 64.0,
            magnify_ms: 90,
            show_bin: true,
            tooltips: true,
            tooltip_delay_ms: 500,
            click_active: ClickActive::Minimize,
            click_many: ClickMany::Cycle,
            pinned: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PinnedApp {
    /// Overrides the name reported by the system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(flatten)]
    pub target: AppTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AppTarget {
    /// An executable or a `.lnk` shortcut.
    Path { path: PathBuf },
    /// A packaged (Store) application.
    Aumid { id: String },
    /// A protocol link such as `ms-settings:`.
    Uri { uri: String },
}

impl PinnedApp {
    pub fn new(target: AppTarget) -> Self {
        Self { name: None, target }
    }
}

/// `%APPDATA%\macosinwindows\config.toml`
pub fn default_path() -> Result<PathBuf, ConfigError> {
    let dir = dirs::config_dir().ok_or(ConfigError::NoConfigDir)?;
    Ok(dir.join("macosinwindows").join("config.toml"))
}

/// Reads the config, or writes and returns a first-run one.
pub fn load_or_init(path: &Path) -> Result<Config, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(toml::from_str(&text)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let config = first_run_config(taskbar_pins_dir().as_deref());
            save(path, &config)?;
            tracing::info!(path = %path.display(), "created default config");
            Ok(config)
        }
        Err(error) => Err(error.into()),
    }
}

pub fn save(path: &Path, config: &Config) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, toml::to_string_pretty(config)?)?;
    Ok(())
}

/// What the shell last wrote about itself, so that [`watch`] does not report it
/// back: the shell already shows it.
static OWN_WRITE: Mutex<Option<String>> = Mutex::new(None);

/// Saves a change the running shell has already applied.
fn save_quietly(path: &Path, config: &Config) -> Result<(), ConfigError> {
    let text = toml::to_string_pretty(config)?;
    if let Ok(mut own) = OWN_WRITE.lock() {
        *own = Some(text);
    }
    save(path, config)
}

/// Changes settings in the file on behalf of the user and returns what it now
/// says. The caller applies it at once, so [`watch`] does not report it again.
pub fn update(path: &Path, change: impl FnOnce(&mut Config)) -> Result<Config, ConfigError> {
    let mut config = load_or_init(path)?;
    change(&mut config);
    save_quietly(path, &config)?;
    Ok(config)
}

/// Replaces the pinned programs in the file, keeping its other settings.
pub fn update_pinned(path: &Path, pinned: Vec<DockItem>) -> Result<(), ConfigError> {
    let mut config = load_or_init(path)?;
    config.dock.pinned = pinned;
    save_quietly(path, &config)
}

/// Stops the warning about Windows' own gestures.
pub fn hide_gesture_hint(path: &Path) -> Result<(), ConfigError> {
    let mut config = load_or_init(path)?;
    config.gestures.hint = false;
    save_quietly(path, &config)
}

/// Replaces the launcher's pinned programs, keeping the other settings.
pub fn update_launcher_pinned(path: &Path, pinned: Vec<PinnedApp>) -> Result<(), ConfigError> {
    let mut config = load_or_init(path)?;
    config.launcher.pinned = Some(pinned);
    save_quietly(path, &config)
}

/// How often the file is looked at.
const WATCH_INTERVAL: Duration = Duration::from_secs(1);

/// Turns file contents into a change to report: `None` when they are the
/// shell's own, unreadable or mean the same as before.
fn change(last: &mut Config, text: &str) -> Option<Config> {
    // Taken, so that only the very write it stands for is ignored: the same
    // settings written by hand later are a change.
    let own = OWN_WRITE.lock().ok().and_then(|mut own| own.take());
    change_with(last, text, own.as_deref())
}

fn change_with(last: &mut Config, text: &str, own: Option<&str>) -> Option<Config> {
    let config: Config = match toml::from_str(text) {
        Ok(config) => config,
        Err(error) => {
            tracing::warn!(%error, "the config has a mistake; the previous one stays");
            return None;
        }
    };
    if config == *last {
        return None;
    }
    *last = config.clone();
    (own != Some(text)).then_some(config)
}

/// Reports the config whenever the file is changed by something other than the
/// shell's own bookkeeping. `publish` runs on a background thread and returning
/// `false` stops it.
pub fn watch(
    path: PathBuf,
    current: Config,
    mut publish: impl FnMut(Config) -> bool + Send + 'static,
) {
    let spawned = thread::Builder::new().name("config".into()).spawn(move || {
        let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let mut seen = modified(&path);
        let mut last = current;
        loop {
            thread::sleep(WATCH_INTERVAL);
            let now = modified(&path);
            if now == seen {
                continue;
            }
            // A file being written may be locked or half there.
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            seen = now;
            if let Some(config) = change(&mut last, &text)
                && !publish(config)
            {
                return;
            }
        }
    });
    if let Err(error) = spawned {
        tracing::error!(%error, "cannot watch the config");
    }
}

fn taskbar_pins_dir() -> Option<PathBuf> {
    let appdata = dirs::config_dir()?;
    Some(appdata.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"))
}

/// File Explorer, the programs pinned to the system taskbar, then Settings.
fn first_run_config(pins_dir: Option<&Path>) -> Config {
    let explorer = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("explorer.exe");

    let mut pinned = vec![PinnedApp::new(AppTarget::Path { path: explorer })];
    pinned.extend(pins_dir.map(shortcuts_in).unwrap_or_default());
    pinned.push(PinnedApp::new(AppTarget::Aumid {
        id: "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"
            .into(),
    }));

    let mut config = Config::default();
    config.dock.pinned = dedup(pinned).into_iter().map(DockItem::App).collect();
    config
}

fn shortcuts_in(dir: &Path) -> Vec<PinnedApp> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
        })
        // Explorer is already added by its executable.
        .filter(|path| {
            path.file_stem()
                .is_none_or(|stem| !stem.eq_ignore_ascii_case("File Explorer"))
        })
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| PinnedApp::new(AppTarget::Path { path }))
        .collect()
}

fn dedup(apps: Vec<PinnedApp>) -> Vec<PinnedApp> {
    let mut seen = HashSet::new();
    apps.into_iter()
        .filter(|app| seen.insert(app.target.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_toml() {
        let mut config = Config::default();
        config.dock.pinned = vec![
            DockItem::App(PinnedApp::new(AppTarget::Path {
                path: PathBuf::from(r"C:\a b\app.exe"),
            })),
            DockItem::Separator,
            DockItem::App(PinnedApp {
                name: Some("Settings".into()),
                target: AppTarget::Uri {
                    uri: "ms-settings:".into(),
                },
            }),
            DockItem::Folder(DockFolder {
                name: "Work".into(),
                apps: vec![
                    PinnedApp::new(AppTarget::Aumid { id: "x!y".into() }),
                    PinnedApp::new(AppTarget::Uri { uri: "a:".into() }),
                ],
            }),
            DockItem::App(PinnedApp::new(AppTarget::Aumid { id: "p!q".into() })),
        ];
        let text = toml::to_string_pretty(&config).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), config);
    }

    #[test]
    fn separators_and_folders_are_written_as_kinds() {
        let text = "[[dock.pinned]]\nkind = \"uri\"\nuri = \"a:\"\n\
                    [[dock.pinned]]\nkind = \"separator\"\n\
                    [[dock.pinned]]\nkind = \"folder\"\nname = \"F\"\n\
                    [[dock.pinned.apps]]\nkind = \"uri\"\nuri = \"b:\"\n";
        let config: Config = toml::from_str(text).unwrap();
        assert_eq!(config.dock.pinned.len(), 3);
        assert_eq!(config.dock.pinned[1], DockItem::Separator);
        assert!(
            matches!(&config.dock.pinned[2], DockItem::Folder(f) if f.name == "F" && f.apps.len() == 1)
        );
        assert_eq!(config.dock.programs().len(), 2);
    }

    #[test]
    fn the_dock_stands_at_the_bottom_unless_told_otherwise() {
        let config: Config = toml::from_str("[dock]\n").unwrap();
        assert_eq!(config.dock.position, DockPosition::Bottom);
        assert!(config.dock.thumbnails && !config.dock.magnification);
        let config: Config = toml::from_str("[dock]\nposition = \"left\"\n").unwrap();
        assert_eq!(config.dock.position, DockPosition::Left);
    }

    #[test]
    fn quick_tiles_have_a_default_set_and_keep_an_empty_one() {
        let config: Config = toml::from_str("[dock]\n").unwrap();
        assert_eq!(config.quick_settings, QuickConfig::default());
        assert_eq!(config.quick_settings.tiles.len(), 6);

        let text = "[[quick_settings.tiles]]\nkind = \"night_light\"\n\
                    [[quick_settings.tiles]]\nkind = \"wifi\"\nwide = true\n\
                    [[quick_settings.tiles]]\nkind = \"night_light\"\n";
        let config: Config = toml::from_str(text).unwrap();
        let tiles = config.quick_settings.unique();
        assert_eq!(tiles.len(), 2);
        assert_eq!(tiles[0].kind, TileKind::NightLight);
        assert!(!tiles[0].wide && tiles[1].wide);

        let mut config = Config::default();
        config.quick_settings.tiles.clear();
        let text = toml::to_string_pretty(&config).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), config);
    }

    #[test]
    fn the_tray_is_on_and_folded_unless_told_otherwise() {
        let config: Config = toml::from_str("[topbar]\n").unwrap();
        assert!(config.topbar.tray && config.topbar.tray_shown.is_empty());
        assert_eq!(config.topbar.bluetooth, Indicator::Auto);
        let text =
            "[topbar]\ntray = false\ntray_shown = [\"telegram.exe\"]\nbluetooth = \"always\"\n";
        let config: Config = toml::from_str(text).unwrap();
        assert!(!config.topbar.tray);
        assert_eq!(config.topbar.tray_shown, ["telegram.exe"]);
        assert_eq!(config.topbar.bluetooth, Indicator::Always);
    }

    #[test]
    fn a_value_may_list_several_shortcuts() {
        let listed: Vec<&str> = shortcuts(" Win+Tab , Ctrl+Win+Up,").collect();
        assert_eq!(listed, ["Win+Tab", "Ctrl+Win+Up"]);
        assert_eq!(shortcuts("").count(), 0);
    }

    #[test]
    fn general_settings_are_written_in_lower_case() {
        let config: Config =
            toml::from_str("[general]\nlanguage = \"en\"\ntheme = \"dark\"\n").unwrap();
        assert_eq!(config.general.language, Language::En);
        assert_eq!(config.general.theme, ThemeChoice::Dark);
        let defaults: Config = toml::from_str("[dock]\n").unwrap();
        assert_eq!(defaults.general, GeneralConfig::default());
    }

    #[test]
    fn only_a_real_change_from_outside_is_reported() {
        let mut last = Config::default();
        assert!(change_with(&mut last, "", None).is_none());
        assert!(change_with(&mut last, "[dock]\nicon_size = \"big\"\n", None).is_none());
        let changed = change_with(&mut last, "[dock]\nicon_size = 24.0\n", None).expect("a change");
        assert_eq!(changed.dock.icon_size, 24.0);
        // The same settings written differently.
        assert!(change_with(&mut last, "[dock]\nicon_size = 24.0\n\n", None).is_none());
    }

    #[test]
    fn the_shells_own_write_is_ignored_once_only() {
        let mut last = Config::default();
        let (a, b) = ("[dock]\nicon_size = 24.0\n", "[dock]\nicon_size = 30.0\n");
        // The shell wrote `a` itself.
        assert!(change_with(&mut last, a, Some(a)).is_none());
        // Somebody changes it, then changes it back: both are real changes.
        assert!(change_with(&mut last, b, None).is_some());
        assert!(change_with(&mut last, a, None).is_some());
    }

    #[test]
    fn a_removed_setting_in_an_old_file_is_ignored() {
        let text = "[dock]\nshow_running = false\nicon_size = 30.0\n";
        let config: Config = toml::from_str(text).unwrap();
        assert_eq!(config.dock.icon_size, 30.0);
        assert!(
            !toml::to_string_pretty(&config)
                .unwrap()
                .contains("show_running")
        );
    }

    #[test]
    fn new_settings_default_to_what_the_shell_did_before() {
        let config: Config = toml::from_str("[dock]\n").unwrap();
        assert_eq!(config.appearance, AppearanceConfig::default());
        assert_eq!(config.appearance.animations, Animations::Normal);
        assert_eq!(config.appearance.accent.color(), None);
        assert!(config.dock.show_bin && config.dock.tooltips);
        assert_eq!(config.dock.tooltip_delay_ms, 500);
        assert_eq!(config.dock.click_active, ClickActive::Minimize);
        assert_eq!(config.dock.click_many, ClickMany::Cycle);
        assert_eq!(
            (config.launcher.columns, config.launcher.icon_size),
            (0, 48)
        );
        assert!(config.topbar.layout && config.topbar.quick_settings);
        assert!(!config.topbar.auto_hide && !config.topbar.seconds);
        assert_eq!(config.topbar.date, DateStyle::Short);
        let actions = config.gestures.actions;
        assert_eq!(actions.swipe3_up, GestureAction::Overview);
        assert_eq!(actions.swipe4_up, GestureAction::None);
        assert_eq!(actions.pinch, GestureAction::Launcher);
        assert_eq!(config.gestures.sensitivity.factor(), 1.0);
    }

    #[test]
    fn new_settings_are_written_in_lower_case() {
        let text = "[appearance]\naccent = \"teal\"\npanels = \"solid\"\n\
                    [gestures.actions]\nswipe4_up = \"quick_settings\"\n";
        let config: Config = toml::from_str(text).unwrap();
        assert_eq!(config.appearance.accent, Accent::Teal);
        assert_eq!(config.appearance.panels, Panels::Solid);
        assert_eq!(
            config.gestures.actions.swipe4_up,
            GestureAction::QuickSettings
        );
        // The rest of the actions keep their defaults.
        assert_eq!(config.gestures.actions.pinch, GestureAction::Launcher);
    }

    #[test]
    fn animations_read_the_old_switch_and_the_new_speeds() {
        let read = |text: &str| -> Animations {
            let config: Config = toml::from_str(text).unwrap();
            config.appearance.animations
        };
        assert_eq!(
            read("[appearance]\nanimations = true\n"),
            Animations::Normal
        );
        assert_eq!(read("[appearance]\nanimations = false\n"), Animations::Off);
        assert_eq!(
            read("[appearance]\nanimations = \"slow\"\n"),
            Animations::Slow
        );
        assert_eq!(
            read("[appearance]\nanimations = \"fast\"\n"),
            Animations::Fast
        );
        // Saved as a word.
        let mut config = Config::default();
        config.appearance.animations = Animations::Fast;
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("animations = \"fast\""), "{text}");
        assert_eq!(Animations::Off.factor(), None);
        assert!(Animations::Fast.factor() < Animations::Slow.factor());
    }

    #[test]
    fn missing_fields_use_defaults() {
        let config: Config = toml::from_str("[dock]\nicon_size = 24.0\n").unwrap();
        assert_eq!(config.dock.icon_size, 24.0);
        assert_eq!(config.dock.slot_size, 44.0);
        assert!(config.dock.pinned.is_empty());
    }

    #[test]
    fn first_run_starts_with_explorer_and_ends_with_settings() {
        let config = first_run_config(None);
        assert_eq!(config.dock.pinned.len(), 2);
        assert!(
            matches!(&config.dock.pinned[0], DockItem::App(PinnedApp { target: AppTarget::Path { path }, .. })
            if path.ends_with("explorer.exe"))
        );
        assert!(matches!(
            config.dock.pinned[1],
            DockItem::App(PinnedApp {
                target: AppTarget::Aumid { .. },
                ..
            })
        ));
    }

    #[test]
    fn launcher_defaults_to_the_win_key_and_no_list_of_its_own() {
        let config: Config = toml::from_str("[dock]\n").unwrap();
        assert!(config.launcher.capture_win_key);
        assert!(config.launcher.pinned.is_none());

        // An emptied list stays empty instead of copying the dock again.
        let mut config = Config::default();
        config.launcher.pinned = Some(Vec::new());
        let text = toml::to_string_pretty(&config).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), config);
    }

    #[test]
    fn the_extended_shortcuts_are_on_and_an_old_file_keeps_them() {
        let config: Config = toml::from_str("[hotkeys]\nhide_app = \"\"\n").unwrap();
        assert!(config.hotkeys.extended);
        assert_eq!(config.hotkeys.close_app, "Win+Q");
        assert!(config.hotkeys.theme.is_empty());
        let config: Config = toml::from_str("[hotkeys]\nextended = false\n").unwrap();
        assert!(!config.hotkeys.extended);
    }

    #[test]
    fn hotkeys_have_defaults_and_can_be_turned_off() {
        let config: Config = toml::from_str("[dock]\n").unwrap();
        assert_eq!(config.hotkeys.hide_app, "Ctrl+Win+H");
        let config: Config = toml::from_str("[hotkeys]\nhide_app = \"\"\n").unwrap();
        assert!(config.hotkeys.hide_app.is_empty());
    }

    #[test]
    fn the_top_bar_is_on_unless_turned_off() {
        let config: Config = toml::from_str("[dock]\n").unwrap();
        assert!(config.topbar.enabled);
        let config: Config = toml::from_str("[topbar]\nenabled = false\n").unwrap();
        assert!(!config.topbar.enabled);
    }

    #[test]
    fn removes_duplicate_targets() {
        let app = PinnedApp::new(AppTarget::Uri { uri: "a:".into() });
        assert_eq!(dedup(vec![app.clone(), app]).len(), 1);
    }
}
