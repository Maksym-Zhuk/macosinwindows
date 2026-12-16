//! What the shell itself can do, offered in the search.

use crate::strings::{self, Strings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    NewDesktop,
    CloseDesktop,
    DarkTheme,
    LightTheme,
    Overview,
    ShowDesktop,
    QuickSettings,
    Notifications,
    ShellSettings,
    TaskManager,
    Sleep,
    Lock,
    Restart,
    ShutDown,
    SignOut,
}

pub const ALL: &[Command] = &[
    Command::NewDesktop,
    Command::CloseDesktop,
    Command::DarkTheme,
    Command::LightTheme,
    Command::Overview,
    Command::ShowDesktop,
    Command::QuickSettings,
    Command::Notifications,
    Command::ShellSettings,
    Command::TaskManager,
    Command::Sleep,
    Command::Lock,
    Command::Restart,
    Command::ShutDown,
    Command::SignOut,
];

impl Command {
    pub fn title(self) -> &'static str {
        self.title_in(strings::get())
    }

    pub fn title_in(self, text: &'static Strings) -> &'static str {
        match self {
            Command::NewDesktop => text.new_desktop,
            Command::CloseDesktop => text.close_desktop,
            Command::DarkTheme => text.dark_theme,
            Command::LightTheme => text.light_theme,
            Command::Overview => text.overview,
            Command::ShowDesktop => text.show_desktop,
            Command::QuickSettings => text.quick_settings,
            Command::Notifications => text.notification_centre,
            Command::ShellSettings => text.shell_settings,
            Command::TaskManager => text.task_manager,
            Command::Sleep => text.sleep,
            Command::Lock => text.lock,
            Command::Restart => text.restart,
            Command::ShutDown => text.shut_down,
            Command::SignOut => text.sign_out,
        }
    }

    pub fn keywords(self) -> &'static [&'static str] {
        match self {
            Command::NewDesktop => &["new desktop", "стіл"],
            Command::CloseDesktop => &["close desktop"],
            Command::DarkTheme => &["dark theme", "темний режим"],
            Command::LightTheme => &["light theme", "світлий режим"],
            Command::Overview => &["overview", "mission control", "усі вікна"],
            Command::ShowDesktop => &["show desktop", "згорнути все"],
            Command::QuickSettings => &["quick settings"],
            Command::Notifications => &["notifications", "календар"],
            Command::ShellSettings => &["shell settings", "config"],
            Command::TaskManager => &["task manager", "процеси"],
            Command::Sleep => &["sleep"],
            Command::Lock => &["lock"],
            Command::Restart => &["restart", "reboot", "перезавантаження"],
            Command::ShutDown => &["shut down", "power off"],
            Command::SignOut => &["sign out", "log out"],
        }
    }

    /// It ends what the user is doing, so it takes a second confirmation.
    pub fn needs_confirmation(self) -> bool {
        matches!(
            self,
            Command::Restart | Command::ShutDown | Command::SignOut
        )
    }
}
