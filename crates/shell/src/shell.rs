//! What the shell's surfaces need to know about each other.

use gpui::{AnyWindowHandle, App, Global, Task, WeakEntity, WindowHandle};
use platform::window_style::SurfaceHandle;

use crate::dock::DockView;
use crate::launcher::LauncherView;
use crate::overview::OverviewView;
use crate::screens::Place;
use crate::search::SearchView;
use crate::switcher::SwitcherView;

#[derive(Default)]
pub struct Shell {
    /// The settings window, which stays while the panels are remade.
    pub settings: Option<AnyWindowHandle>,
    pub dock: Option<WeakEntity<DockView>>,
    pub search: Option<WindowHandle<SearchView>>,
    pub search_visible: bool,
    /// The notification centre, while open.
    pub notifications: Option<AnyWindowHandle>,
    /// The panel of quick settings, while open.
    pub quick: Option<AnyWindowHandle>,
    /// The top bars' windows, to keep them above the desktop switcher.
    pub bars: Vec<SurfaceHandle>,
    pub bar_views: Vec<WeakEntity<crate::topbar::TopBarView>>,
    /// The windows that are kept hidden, moved to the pointer's monitor.
    pub hidden: Vec<(SurfaceHandle, Place)>,
    pub follow: Option<Task<()>>,
    pub switcher: Option<WindowHandle<SwitcherView>>,
    pub overview: Option<WindowHandle<OverviewView>>,
    pub overview_visible: bool,
    pub launcher: Option<WindowHandle<LauncherView>>,
    pub launcher_visible: bool,
}

impl Global for Shell {}

/// The dock, once it exists.
pub fn dock(cx: &App) -> Option<WeakEntity<DockView>> {
    cx.try_global::<Shell>()?.dock.clone()
}

pub fn launcher(cx: &App) -> Option<WindowHandle<LauncherView>> {
    cx.try_global::<Shell>()?.launcher
}

pub fn search(cx: &App) -> Option<WindowHandle<SearchView>> {
    cx.try_global::<Shell>()?.search
}

pub fn search_visible(cx: &App) -> bool {
    cx.try_global::<Shell>()
        .is_some_and(|shell| shell.search_visible)
}

pub fn bars(cx: &App) -> Vec<SurfaceHandle> {
    cx.try_global::<Shell>()
        .map(|shell| shell.bars.clone())
        .unwrap_or_default()
}

pub fn switcher(cx: &App) -> Option<WindowHandle<SwitcherView>> {
    cx.try_global::<Shell>()?.switcher
}

pub fn overview(cx: &App) -> Option<WindowHandle<OverviewView>> {
    cx.try_global::<Shell>()?.overview
}

pub fn overview_visible(cx: &App) -> bool {
    cx.try_global::<Shell>()
        .is_some_and(|shell| shell.overview_visible)
}

pub fn launcher_visible(cx: &App) -> bool {
    cx.try_global::<Shell>()
        .is_some_and(|shell| shell.launcher_visible)
}
