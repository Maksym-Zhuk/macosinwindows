//! What the settings window offers, described once: the pages and the search
//! show the same items. Pure logic.

use config::{Config, GestureAction};

use crate::shortcuts::{self, Id};
use crate::strings::{self, Strings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Appearance,
    Dock,
    TopBar,
    Launcher,
    Gestures,
    Shortcuts,
    Search,
}

pub const PAGES: [Page; 8] = [
    Page::General,
    Page::Appearance,
    Page::Dock,
    Page::TopBar,
    Page::Launcher,
    Page::Gestures,
    Page::Shortcuts,
    Page::Search,
];

impl Page {
    pub fn title(self, text: &Strings) -> &'static str {
        match self {
            Page::General => text.page_general,
            Page::Appearance => text.page_appearance,
            Page::Dock => text.page_dock,
            Page::TopBar => text.page_topbar,
            Page::Launcher => text.page_launcher,
            Page::Gestures => text.page_gestures,
            Page::Shortcuts => text.page_shortcuts,
            Page::Search => text.page_search,
        }
    }

    /// A glyph of the icon font.
    pub fn glyph(self) -> &'static str {
        match self {
            Page::General => "\u{E713}",
            Page::Appearance => "\u{E790}",
            Page::Dock => "\u{E90E}",
            Page::TopBar => "\u{E90D}",
            Page::Launcher => "\u{E71D}",
            Page::Gestures => "\u{E7C9}",
            Page::Shortcuts => "\u{E765}",
            Page::Search => "\u{E721}",
        }
    }

    /// A line of explanation above the items.
    pub fn note(self, text: &Strings) -> Option<&'static str> {
        match self {
            Page::Shortcuts => Some(text.shortcut_hint),
            Page::Gestures => Some(text.gesture_actions_hint),
            _ => None,
        }
    }

    /// Puts what the page sets back to the defaults. The pinned programs, the
    /// start with Windows and the hidden taskbar are left alone: they are not
    /// preferences of looks.
    pub fn reset(self, config: &mut Config) {
        let defaults = Config::default();
        match self {
            Page::General => config.general.language = defaults.general.language,
            Page::Appearance => {
                config.general.theme = defaults.general.theme;
                config.appearance = defaults.appearance;
            }
            Page::Dock => {
                let dock = &mut config.dock;
                let kept = (std::mem::take(&mut dock.pinned), dock.replace_taskbar);
                *dock = defaults.dock;
                (dock.pinned, dock.replace_taskbar) = kept;
            }
            Page::TopBar => config.topbar = defaults.topbar,
            Page::Launcher => {
                let launcher = &mut config.launcher;
                let pinned = launcher.pinned.take();
                *launcher = defaults.launcher;
                launcher.pinned = pinned;
            }
            Page::Gestures => config.gestures = defaults.gestures,
            Page::Shortcuts => config.hotkeys = defaults.hotkeys,
            Page::Search => config.search = defaults.search,
        }
    }
}

/// A setting that is a text of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    WebAddress,
}

pub fn value(config: &mut Config, field: Field) -> &mut String {
    match field {
        Field::WebAddress => &mut config.search.web_url,
    }
}

/// The gestures that can be given an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    Swipe3Up,
    Swipe3Down,
    Swipe4Up,
    Swipe4Down,
    Swipe3Sideways,
    Swipe4Sideways,
    Pinch,
    Spread,
    EdgeSwipe,
}

pub const TOUCHES: [Touch; 9] = [
    Touch::Swipe3Up,
    Touch::Swipe3Down,
    Touch::Swipe4Up,
    Touch::Swipe4Down,
    Touch::Swipe3Sideways,
    Touch::Swipe4Sideways,
    Touch::Pinch,
    Touch::Spread,
    Touch::EdgeSwipe,
];

impl Touch {
    pub fn slot(self, config: &mut Config) -> &mut GestureAction {
        let actions = &mut config.gestures.actions;
        match self {
            Touch::Swipe3Up => &mut actions.swipe3_up,
            Touch::Swipe3Down => &mut actions.swipe3_down,
            Touch::Swipe4Up => &mut actions.swipe4_up,
            Touch::Swipe4Down => &mut actions.swipe4_down,
            Touch::Swipe3Sideways => &mut actions.swipe3_sideways,
            Touch::Swipe4Sideways => &mut actions.swipe4_sideways,
            Touch::Pinch => &mut actions.pinch,
            Touch::Spread => &mut actions.spread,
            Touch::EdgeSwipe => &mut actions.edge_swipe,
        }
    }

    /// What this gesture can be set to.
    pub fn choices(self) -> &'static [GestureAction] {
        match self {
            Touch::Swipe3Sideways | Touch::Swipe4Sideways => &GestureAction::SIDEWAYS,
            _ => &GestureAction::GENERAL,
        }
    }

    fn name(self, text: &Strings) -> &'static str {
        match self {
            Touch::Swipe3Up => text.swipe3_up,
            Touch::Swipe3Down => text.swipe3_down,
            Touch::Swipe4Up => text.swipe4_up,
            Touch::Swipe4Down => text.swipe4_down,
            Touch::Swipe3Sideways => text.swipe3_sideways,
            Touch::Swipe4Sideways => text.swipe4_sideways,
            Touch::Pinch => text.pinch,
            Touch::Spread => text.spread,
            Touch::EdgeSwipe => text.edge_swipe,
        }
    }
}

pub fn action_name(action: GestureAction, text: &Strings) -> &'static str {
    match action {
        GestureAction::Overview => text.overview,
        GestureAction::AppWindows => text.app_windows,
        GestureAction::Launcher => text.page_launcher,
        GestureAction::Search => text.page_search,
        GestureAction::QuickSettings => text.quick_settings,
        GestureAction::Notifications => text.notification_centre,
        GestureAction::ShowDesktop => text.show_desktop,
        GestureAction::Desktops => text.action_desktops,
        GestureAction::None => text.action_none,
    }
}

/// The action after this one among `choices`.
pub fn next_action(current: GestureAction, choices: &[GestureAction]) -> GestureAction {
    let at = choices.iter().position(|&known| known == current);
    choices[at.map_or(0, |at| (at + 1) % choices.len())]
}

/// One line of the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Language,
    Autostart,
    HideTaskbar,
    ConfigFile,
    Restart,
    Theme,
    Accent,
    Panels,
    Animations,
    DockIconSize,
    DockSlot,
    DockMargin,
    DockPosition,
    DockAutoHide,
    DockMonitor,
    DockBin,
    DockThumbnails,
    DockMagnify,
    DockMagnified,
    DockMagnifySpeed,
    Tooltips,
    TooltipDelay,
    ClickActive,
    ClickMany,
    TopBar,
    BarAutoHide,
    BarLayout,
    BarNetwork,
    BarVolume,
    BarBattery,
    BarQuick,
    BarDate,
    BarSeconds,
    BarTray,
    BarBluetooth,
    WinKey,
    LauncherColumns,
    LauncherIcons,
    Gestures,
    GestureHint,
    Sensitivity,
    Gesture(Touch),
    /// The extended shortcuts as a whole.
    KeysExtended,
    Key(Id),
    Files,
    WebAddress,
}

impl Setting {
    /// Every setting, page by page.
    pub fn all() -> Vec<Setting> {
        use Setting::*;
        let mut all = vec![
            Language,
            Autostart,
            HideTaskbar,
            ConfigFile,
            Restart,
            Theme,
            Accent,
            Panels,
            Animations,
            DockIconSize,
            DockSlot,
            DockMargin,
            DockPosition,
            DockAutoHide,
            DockMonitor,
            DockBin,
            DockThumbnails,
            DockMagnify,
            DockMagnified,
            DockMagnifySpeed,
            Tooltips,
            TooltipDelay,
            ClickActive,
            ClickMany,
            TopBar,
            BarAutoHide,
            BarLayout,
            BarNetwork,
            BarVolume,
            BarBattery,
            BarQuick,
            BarDate,
            BarSeconds,
            BarTray,
            BarBluetooth,
            WinKey,
            LauncherColumns,
            LauncherIcons,
            Gestures,
            GestureHint,
            Sensitivity,
        ];
        all.extend(TOUCHES.map(Gesture));
        all.push(KeysExtended);
        all.extend(shortcuts::ALL.iter().map(|def| Key(def.id)));
        all.extend([Files, WebAddress]);
        all
    }

    pub fn page(self) -> Page {
        use Setting::*;
        match self {
            Language | Autostart | HideTaskbar | ConfigFile | Restart => Page::General,
            Theme | Accent | Panels | Animations => Page::Appearance,
            DockIconSize | DockSlot | DockMargin | DockPosition | DockAutoHide | DockMonitor
            | DockBin | DockThumbnails | DockMagnify | DockMagnified | DockMagnifySpeed
            | Tooltips | TooltipDelay | ClickActive | ClickMany => Page::Dock,
            TopBar | BarAutoHide | BarLayout | BarNetwork | BarVolume | BarBattery | BarQuick
            | BarDate | BarSeconds | BarTray | BarBluetooth => Page::TopBar,
            WinKey | LauncherColumns | LauncherIcons => Page::Launcher,
            Gestures | GestureHint | Sensitivity | Gesture(_) => Page::Gestures,
            KeysExtended | Key(_) => Page::Shortcuts,
            Files | WebAddress => Page::Search,
        }
    }

    /// Whether this computer has anything to set.
    pub fn applies(self, monitors: usize) -> bool {
        self != Setting::DockMonitor || monitors > 1
    }

    pub fn name(self, text: &Strings) -> &'static str {
        use Setting::*;
        match self {
            Language => text.language,
            Autostart => text.autostart,
            HideTaskbar => text.hide_taskbar,
            ConfigFile => "config.toml",
            Restart => text.restart_name,
            Theme => text.shell_theme,
            Accent => text.accent,
            Panels => text.panels_look,
            Animations => text.animations,
            DockIconSize => text.icon_size,
            DockSlot => text.slot_size,
            DockMargin => text.dock_margin,
            DockPosition => text.dock_position,
            DockThumbnails => text.dock_thumbnails,
            DockMagnify => text.dock_magnify,
            DockMagnified => text.dock_magnified,
            DockMagnifySpeed => text.dock_magnify_speed,
            DockAutoHide | BarAutoHide => text.auto_hide,
            DockMonitor => text.dock_monitor,
            DockBin => text.show_bin,
            Tooltips => text.tooltips,
            TooltipDelay => text.tooltip_delay,
            ClickActive => text.click_active,
            ClickMany => text.click_many,
            TopBar => text.show_topbar,
            BarLayout => text.bar_layout,
            BarNetwork => text.bar_network,
            BarVolume => text.bar_volume,
            BarBattery => text.bar_battery,
            BarQuick => text.bar_quick,
            BarDate => text.bar_date,
            BarSeconds => text.bar_seconds,
            BarTray => text.bar_tray,
            BarBluetooth => text.bar_bluetooth,
            WinKey => text.capture_win,
            LauncherColumns => text.launcher_columns,
            LauncherIcons => text.icon_size,
            Gestures => text.gestures_on,
            GestureHint => text.warn_gestures,
            Sensitivity => text.sensitivity,
            Gesture(touch) => touch.name(text),
            KeysExtended => text.keys_extended,
            Key(id) => shortcuts::label(id, text),
            Files => text.file_search,
            WebAddress => text.web_address,
        }
    }

    /// A line under the name, where the name alone is not enough.
    pub fn hint(self, text: &Strings) -> Option<&'static str> {
        use Setting::*;
        match self {
            Language => Some(text.language_hint),
            HideTaskbar => Some(text.hide_taskbar_hint),
            Accent => Some(text.accent_hint),
            Panels => Some(text.panels_hint),
            Animations => Some(text.animations_hint),
            DockAutoHide | BarAutoHide => Some(text.auto_hide_hint),
            ClickActive => Some(text.click_active_hint),
            DockMagnify => Some(text.dock_magnify_hint),
            BarTray => Some(text.bar_tray_hint),
            KeysExtended => Some(text.keys_extended_hint),
            LauncherColumns => Some(text.launcher_columns_hint),
            Sensitivity => Some(text.sensitivity_hint),
            _ => None,
        }
    }

    /// Whether a search for `query` (lower case) finds this setting by its
    /// name or its line of explanation, in either language, or by its page.
    pub fn matches(self, query: &str) -> bool {
        [strings::get(), strings::other()].into_iter().any(|text| {
            let found = |line: &str| line.to_lowercase().contains(query);
            found(self.name(text))
                || self.hint(text).is_some_and(found)
                || found(self.page().title(text))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_has_a_name_in_both_languages() {
        for text in [&strings::UK, &strings::EN] {
            for setting in Setting::all() {
                assert!(!setting.name(text).is_empty(), "{setting:?}");
                assert!(setting.hint(text).is_none_or(|hint| !hint.is_empty()));
            }
        }
    }

    #[test]
    fn no_setting_is_listed_twice() {
        let all = Setting::all();
        for (index, setting) in all.iter().enumerate() {
            assert!(!all[..index].contains(setting), "{setting:?}");
        }
    }

    #[test]
    fn a_search_finds_names_hints_and_pages_in_either_language() {
        assert!(Setting::Animations.matches("анімац"));
        assert!(Setting::Animations.matches("animat"));
        // From the line of explanation.
        assert!(Setting::Panels.matches("крізь"));
        // From the page.
        assert!(Setting::Tooltips.matches("док"));
        assert!(!Setting::Tooltips.matches("жест"));
    }

    #[test]
    fn a_reset_puts_back_the_page_but_keeps_the_pinned_programs() {
        let mut config = Config::default();
        config.dock.icon_size = 60.0;
        config.dock.replace_taskbar = true;
        config.dock.pinned = vec![config::DockItem::App(config::PinnedApp::new(
            config::AppTarget::Uri { uri: "a:".into() },
        ))];
        config.topbar.seconds = true;
        Page::Dock.reset(&mut config);
        assert_eq!(config.dock.icon_size, Config::default().dock.icon_size);
        assert!(config.dock.replace_taskbar);
        assert_eq!(config.dock.pinned.len(), 1);
        // Other pages are not touched.
        assert!(config.topbar.seconds);
        Page::TopBar.reset(&mut config);
        assert!(!config.topbar.seconds);
    }

    #[test]
    fn resetting_the_launcher_keeps_its_pinned_programs() {
        let mut config = Config::default();
        config.launcher.columns = 10;
        config.launcher.pinned = Some(vec![config::PinnedApp::new(config::AppTarget::Uri {
            uri: "a:".into(),
        })]);
        Page::Launcher.reset(&mut config);
        assert_eq!(config.launcher.columns, 0);
        assert_eq!(config.launcher.pinned.as_ref().map(Vec::len), Some(1));
    }

    #[test]
    fn a_gesture_goes_through_its_choices_and_round() {
        let general = Touch::Pinch.choices();
        let mut action = GestureAction::Overview;
        for _ in 0..general.len() {
            action = next_action(action, general);
        }
        assert_eq!(action, GestureAction::Overview);
        let sideways = Touch::Swipe3Sideways.choices();
        assert_eq!(
            next_action(GestureAction::Desktops, sideways),
            GestureAction::None
        );
        // An action that is not offered here starts the list again.
        assert_eq!(
            next_action(GestureAction::Search, sideways),
            GestureAction::Desktops
        );
    }
}
