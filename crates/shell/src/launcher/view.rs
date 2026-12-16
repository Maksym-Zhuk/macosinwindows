use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use config::{AppTarget, PinnedApp};
use gpui::{
    Animation, AnimationExt as _, AnyElement, AnyWindowHandle, App, AppContext as _,
    BorrowAppContext as _, ClickEvent, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    ease_out_quint, img, point, px,
};
use platform::app_index::IndexedApp;
use platform::window_style::SurfaceHandle;
use platform::windows_tracker::WindowId;
use ui::TextInput;

use super::actions::{self, Action};
use super::{grid, search};
use crate::menu::{Closed, Placement};
use crate::shell::{self, Shell};
use crate::{screens, strings};

/// Icons are extracted and applied in groups of this size.
const ICON_BATCH: usize = 8;
/// Time for the focus to settle after the context menu lost it.
const MENU_FOCUS_DELAY: Duration = Duration::from_millis(80);
const MAX_COLUMNS: usize = 6;
/// The most the settings offer.
const MAX_COLUMNS_SET: usize = 12;

struct Program {
    name: SharedString,
    alias: String,
    target: AppTarget,
}

/// One cell of the grid.
struct Item {
    name: SharedString,
    target: AppTarget,
}

/// A pinned program being dragged to another place.
struct DraggedPin {
    index: usize,
    icon: Option<PathBuf>,
}

struct DragPreview {
    icon: Option<PathBuf>,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = cx.global::<ui::Theme>().launcher_icon_size;
        div()
            .size(size)
            .children(self.icon.clone().map(|path| img(path).size(size)))
    }
}

pub struct LauncherView {
    pinned: Vec<PinnedApp>,
    config_path: PathBuf,
    /// All installed programs, in order.
    programs: Vec<Program>,
    /// What is on screen now: pinned then all, or the search results.
    items: Vec<Item>,
    /// How many items each section holds.
    sections: Vec<usize>,
    selected: usize,
    columns: usize,
    /// The size the icons were extracted for.
    icon_size: u32,
    input: Entity<TextInput>,
    icons: HashMap<AppTarget, PathBuf>,
    /// Names of pinned programs that are not in the index.
    names: HashMap<AppTarget, SharedString>,
    requested: HashSet<AppTarget>,
    scanning: bool,
    scroll: ScrollHandle,
    surface: Option<SurfaceHandle>,
    visible: bool,
    /// The window has had the focus since it was last shown.
    was_active: bool,
    /// The window to give the focus back to.
    previous: Option<WindowId>,
    menu: Option<AnyWindowHandle>,
    /// A context menu is open or opening, so losing the focus is expected.
    menu_open: bool,
    /// Restarts the opening animation each time.
    shows: u64,
    _subscriptions: [Subscription; 2],
}

/// How many programs fit in a row on a screen this wide.
/// `wanted` is the setting: 0 follows the screen, a number is the most that
/// is put in a row.
fn columns_for(width: Pixels, theme: &ui::Theme, wanted: u32) -> usize {
    let columns = ((width * 0.75) / theme.launcher_cell_width).floor() as usize;
    if wanted == 0 {
        return columns.clamp(3, MAX_COLUMNS);
    }
    let room = ((width * 0.92) / theme.launcher_cell_width).floor() as usize;
    (wanted as usize).min(room).clamp(3, MAX_COLUMNS_SET)
}

impl LauncherView {
    pub fn new(
        pinned: Vec<PinnedApp>,
        config_path: PathBuf,
        surface: Option<SurfaceHandle>,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let wanted = cx
            .global::<crate::surfaces::Resources>()
            .config
            .launcher
            .columns;
        let columns = columns_for(width, cx.global::<ui::Theme>(), wanted);
        let input = cx.new(|cx| TextInput::new(strings::get().search_placeholder, cx));
        let typed = cx.subscribe(&input, |this, _, _: &ui::Changed, cx| {
            this.selected = 0;
            this.rebuild(cx);
            this.scroll_to_selected();
        });
        // Losing the focus closes the launcher, unless its own menu took it.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.was_active = true;
            } else if this.was_active && !this.menu_open {
                this.hide(false, cx);
            }
        });
        let mut this = Self {
            pinned,
            config_path,
            programs: Vec::new(),
            items: Vec::new(),
            sections: Vec::new(),
            selected: 0,
            columns,
            icon_size: f32::from(cx.global::<ui::Theme>().launcher_icon_size) as u32,
            input,
            icons: HashMap::new(),
            names: HashMap::new(),
            requested: HashSet::new(),
            scanning: false,
            scroll: ScrollHandle::new(),
            surface,
            visible: false,
            was_active: false,
            previous: None,
            menu: None,
            menu_open: false,
            shows: 0,
            _subscriptions: [typed, activation],
        };
        this.rebuild(cx);
        this.load_icons(cx);
        this.refresh_index(cx);
        this
    }

    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The window may have moved to a monitor of another size.
        let wanted = cx
            .global::<crate::surfaces::Resources>()
            .config
            .launcher
            .columns;
        self.columns = columns_for(
            window.viewport_size().width,
            cx.global::<ui::Theme>(),
            wanted,
        );
        // The icons are drawn at the size the settings give now.
        let icon = f32::from(cx.global::<ui::Theme>().launcher_icon_size) as u32;
        if icon != self.icon_size {
            self.icon_size = icon;
            self.icons.clear();
            self.requested.clear();
            self.load_icons(cx);
        }
        self.visible = true;
        self.was_active = false;
        self.menu_open = false;
        self.selected = 0;
        self.shows += 1;
        self.input.update(cx, |input, cx| input.clear(cx));
        self.rebuild(cx);
        self.scroll.set_offset(point(px(0.), px(0.)));
        // The list shown now may be replaced when the scan finishes.
        self.refresh_index(cx);
        window.focus(&self.input.focus_handle(cx), cx);
        announce(true, cx);
        self.take_focus(true, cx);
        cx.notify();
    }

    /// With `restore` the window that had the focus before gets it back.
    pub fn hide(&mut self, restore: bool, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.menu_open = false;
        if let Some(menu) = self.menu.take() {
            cx.defer(move |cx| crate::menu::close(menu, cx));
        }
        announce(false, cx);
        let previous = crate::desktop::refocus_target(self.previous.take().filter(|_| restore), cx);
        let surface = self.surface;
        let theme = cx.global::<ui::Theme>().clone();
        // Window messages must not be sent from inside an update.
        cx.foreground_executor()
            .spawn(async move {
                if let Some(previous) = previous {
                    platform::window_ops::focus(previous);
                }
                if let Some(surface) = surface {
                    crate::motion::fade_out(surface, &theme, move || surface.set_visible(false));
                }
            })
            .detach();
        cx.notify();
    }

    /// Puts the launcher in front with the keyboard, and the dock above it.
    fn take_focus(&self, remember: bool, cx: &mut Context<Self>) {
        let Some(surface) = self.surface else {
            return;
        };
        let theme = cx.global::<ui::Theme>().clone();
        cx.spawn(async move |this, cx| {
            let previous = crate::motion::fade_in(surface, &theme, || surface.show_focused());
            if remember {
                let _ = this.update(cx, |this, _| this.previous = previous);
            }
            let dock = cx.update(|cx| {
                shell::dock(cx).and_then(|dock| dock.read_with(cx, |dock, _| dock.surface()).ok())
            });
            if let Some(Some(dock)) = dock {
                dock.raise();
            }
        })
        .detach();
    }

    fn refresh_index(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { platform::app_index::scan() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.scanning = false;
                this.replace_programs(found, cx);
            });
        })
        .detach();
    }

    fn replace_programs(&mut self, found: Vec<IndexedApp>, cx: &mut Context<Self>) {
        let unchanged = found.len() == self.programs.len()
            && found
                .iter()
                .zip(&self.programs)
                .all(|(new, old)| new.target == old.target && new.name == old.name.as_ref());
        if unchanged {
            return;
        }
        self.programs = found
            .into_iter()
            .map(|app| Program {
                alias: search::alias(&app.target),
                name: app.name.into(),
                target: app.target,
            })
            .collect();
        self.rebuild(cx);
        self.load_icons(cx);
    }

    fn name_of(&self, pinned: &PinnedApp) -> SharedString {
        if let Some(name) = &pinned.name {
            return name.clone().into();
        }
        self.programs
            .iter()
            .find(|program| program.target == pinned.target)
            .map(|program| program.name.clone())
            .or_else(|| self.names.get(&pinned.target).cloned())
            .unwrap_or_default()
    }

    /// Recomputes what is on screen from the query.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).text().to_owned();
        let item = |program: &Program| Item {
            name: program.name.clone(),
            target: program.target.clone(),
        };
        if query.trim().is_empty() {
            let pinned = self.pinned.iter().map(|pinned| Item {
                name: self.name_of(pinned),
                target: pinned.target.clone(),
            });
            self.items = pinned.chain(self.programs.iter().map(item)).collect();
            self.sections = vec![self.pinned.len(), self.programs.len()];
        } else {
            let mut found: Vec<(u8, &Program)> = self
                .programs
                .iter()
                .filter_map(|program| {
                    let score = search::score(&program.name, &program.alias, &query)?;
                    Some((score, program))
                })
                .collect();
            // Stable, so equal matches stay in alphabetical order.
            found.sort_by_key(|(score, _)| *score);
            self.items = found
                .into_iter()
                .map(|(_, program)| item(program))
                .collect();
            self.sections = vec![self.items.len()];
        }
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
        cx.notify();
    }

    /// Extracts the icons that are still missing, a few at a time.
    fn load_icons(&mut self, cx: &mut Context<Self>) {
        // Twice the logical size covers scaling up to 200 %.
        let size = f32::from(cx.global::<ui::Theme>().launcher_icon_size) as u32 * 2;
        let indexed: HashSet<&AppTarget> = self.programs.iter().map(|p| &p.target).collect();
        let wanted: Vec<(AppTarget, bool)> = self
            .pinned
            .iter()
            .map(|pinned| (&pinned.target, !indexed.contains(&pinned.target)))
            .chain(self.programs.iter().map(|p| (&p.target, false)))
            .filter(|(target, _)| !self.requested.contains(target))
            .map(|(target, needs_name)| (target.clone(), needs_name))
            .collect();
        self.requested
            .extend(wanted.iter().map(|(target, _)| target.clone()));
        if wanted.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            for batch in wanted.chunks(ICON_BATCH) {
                let batch = batch.to_vec();
                let loaded = cx
                    .background_executor()
                    .spawn(async move {
                        batch
                            .into_iter()
                            .map(|(target, needs_name)| {
                                let icon = platform::icons::app_icon(&target, size)
                                    .inspect_err(|error| tracing::warn!(%error, ?target, "no icon"))
                                    .ok();
                                let name = needs_name
                                    .then(|| platform::icons::display_name(&target))
                                    .flatten();
                                (target, icon, name)
                            })
                            .collect::<Vec<_>>()
                    })
                    .await;
                let updated = this.update(cx, |this, cx| {
                    let mut renamed = false;
                    for (target, icon, name) in loaded {
                        if let Some(name) = name {
                            this.names.insert(target.clone(), name.into());
                            renamed = true;
                        }
                        if let Some(icon) = icon {
                            this.icons.insert(target, icon);
                        }
                    }
                    if renamed {
                        this.rebuild(cx);
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// The row of the scrolled list that holds the selection, or its heading
    /// when the row is the first of its section.
    fn scroll_to_selected(&self) {
        let searching = self.sections.len() == 1;
        let mut child = 0;
        let mut start = 0;
        for &length in &self.sections {
            if length == 0 {
                continue;
            }
            let heading = child;
            child += usize::from(!searching);
            if self.selected < start + length {
                let row = (self.selected - start) / self.columns;
                self.scroll
                    .scroll_to_item(if row == 0 { heading } else { child + row });
                return;
            }
            child += length.div_ceil(self.columns);
            start += length;
        }
    }

    fn launch(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        self.start(item.target.clone(), false, cx);
    }

    fn start(&mut self, target: AppTarget, elevated: bool, cx: &mut Context<Self>) {
        // The program is started while the launcher still has the focus, so
        // that it may take it over.
        cx.background_executor()
            .spawn(async move {
                let started = if elevated {
                    platform::launch::launch_elevated(&target)
                } else {
                    platform::launch::launch(&target)
                };
                if let Err(error) = started {
                    tracing::warn!(%error, ?target, "cannot start");
                }
            })
            .detach();
        self.hide(false, cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let direction = match event.keystroke.key.as_str() {
            "escape" => {
                if self.input.read(cx).text().is_empty() {
                    self.hide(true, cx);
                } else {
                    self.input.update(cx, |input, cx| input.clear(cx));
                }
                None
            }
            "enter" => {
                self.launch(self.selected, cx);
                None
            }
            "left" => Some(grid::Direction::Left),
            "right" => Some(grid::Direction::Right),
            "up" => Some(grid::Direction::Up),
            "down" => Some(grid::Direction::Down),
            _ => return,
        };
        if let Some(direction) = direction {
            let rows = grid::rows(&self.sections, self.columns);
            self.selected = grid::step(&rows, self.selected, direction);
            self.scroll_to_selected();
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn open_menu(&mut self, index: usize, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(target) = self.items.get(index).map(|item| item.target.clone()) else {
            return;
        };
        if let Some(menu) = self.menu.take() {
            cx.defer(move |cx| crate::menu::close(menu, cx));
        }
        self.selected = index;
        self.menu_open = true;
        cx.notify();

        let in_launcher = self.pinned.iter().any(|pinned| pinned.target == target);
        cx.spawn(async move |this, cx| {
            let probed = target.clone();
            let identity = cx
                .background_executor()
                .spawn(async move { platform::identity::of_target(&probed) })
                .await;
            let opening = cx.update(|cx| {
                let dock_key = shell::dock(cx).and_then(|dock| {
                    dock.read_with(cx, |dock, _| dock.pinned_key(&target, &identity))
                        .ok()
                        .flatten()
                });
                let rows = actions::rows(actions::Program {
                    target,
                    identity,
                    dock_key,
                    in_launcher,
                });
                let screen = screens::at_cursor(cx).unwrap_or_default();
                let on_close = |closed, cx: &mut App| {
                    super::with_view(cx, |view, _, cx| view.menu_closed(closed, cx));
                };
                crate::menu::open(rows, Placement::At(position), screen, on_close, cx)
            });
            match opening.await {
                Ok(menu) => {
                    let _ = this.update(cx, |this, _| this.menu = Some(menu));
                }
                Err(error) => {
                    tracing::warn!(%error, "cannot open the menu");
                    let _ = this.update(cx, |this, _| this.menu_open = false);
                }
            }
        })
        .detach();
    }

    fn menu_closed(&mut self, closed: Closed<Action>, cx: &mut Context<Self>) {
        self.menu = None;
        self.menu_open = false;
        match closed {
            Closed::Picked(action) => {
                self.perform(action, cx);
                if self.visible {
                    self.take_focus(false, cx);
                }
            }
            Closed::Escaped => self.take_focus(false, cx),
            // A click on the launcher keeps it; one elsewhere closes it.
            Closed::Deactivated => {
                cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(MENU_FOCUS_DELAY).await;
                    cx.update(|cx| {
                        super::with_view(cx, |view, window, cx| {
                            if !window.is_window_active() && !view.menu_open {
                                view.hide(false, cx);
                            }
                        });
                    });
                })
                .detach();
            }
        }
    }

    fn perform(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Open(target) => self.start(target, false, cx),
            Action::RunAsAdmin(target) => self.start(target, true, cx),
            Action::ShowLocation(path) => {
                show_location(path, cx);
                self.hide(false, cx);
            }
            Action::PinDock(target, identity) => {
                if let Some(dock) = shell::dock(cx) {
                    let _ = dock.update(cx, |dock, cx| dock.pin_target(target, identity, cx));
                }
            }
            Action::UnpinDock(key) => {
                if let Some(dock) = shell::dock(cx) {
                    let _ = dock.update(cx, |dock, cx| dock.unpin(&key, cx));
                }
            }
            Action::PinLauncher(target) => {
                self.pinned.push(PinnedApp::new(target));
                self.pins_changed(cx);
            }
            Action::UnpinLauncher(target) => {
                self.pinned.retain(|pinned| pinned.target != target);
                self.pins_changed(cx);
            }
        }
    }

    /// Moves a pinned program to the place of another one.
    fn reorder(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from != to && from < self.pinned.len() && to < self.pinned.len() {
            let moved = self.pinned.remove(from);
            self.pinned.insert(to, moved);
            self.selected = to;
            self.pins_changed(cx);
        }
    }

    fn pins_changed(&mut self, cx: &mut Context<Self>) {
        save_pinned(self.config_path.clone(), self.pinned.clone(), cx);
        self.rebuild(cx);
        self.load_icons(cx);
    }

    fn cell(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<ui::Theme>();
        let item = &self.items[index];
        let icon = self.icons.get(&item.target).cloned();
        let icon_size = theme.launcher_icon_size;
        let picture = match icon.clone() {
            Some(path) => img(path).size(icon_size).into_any_element(),
            None => div()
                .size(icon_size)
                .rounded(theme.radius_button)
                .bg(theme.placeholder_bg)
                .into_any_element(),
        };
        let hover_bg = theme.hover_bg;
        // Only the pinned programs of the unfiltered list can be rearranged.
        let pin = (self.sections.len() > 1 && index < self.pinned.len()).then_some(index);

        let cell = div()
            .id(index)
            .w(theme.launcher_cell_width)
            .h(theme.launcher_cell_height)
            .flex()
            .flex_col()
            .items_center()
            .pt(theme.spacing * 3.)
            .gap(theme.spacing * 2.)
            .rounded(theme.radius_button)
            .hover(move |style| style.bg(hover_bg))
            .child(picture)
            .child(
                div()
                    .w_full()
                    .px(theme.spacing)
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_center()
                    .child(item.name.clone()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.launch(index, cx);
            }))
            .on_aux_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.is_right_click() {
                    cx.stop_propagation();
                    this.open_menu(index, event.position(), cx);
                }
            }));
        let cell = if index == self.selected {
            cell.bg(theme.selected_bg)
        } else {
            cell
        };
        match pin {
            Some(pin) => cell
                .on_drag(DraggedPin { index: pin, icon }, |dragged, _, _, cx| {
                    cx.new(|_| DragPreview {
                        icon: dragged.icon.clone(),
                    })
                })
                .on_drop(cx.listener(move |this, dragged: &DraggedPin, _, cx| {
                    this.reorder(dragged.index, pin, cx);
                }))
                .into_any_element(),
            None => cell.into_any_element(),
        }
    }

    /// Headings and rows, as direct children of the scrolled list.
    fn list(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.global::<ui::Theme>();
        let width = theme.launcher_cell_width * self.columns as f32;
        let (heading_size, spacing) = (theme.heading_text_size, theme.spacing);
        let secondary = theme.text_secondary;
        if self.items.is_empty() {
            let message = if self.programs.is_empty() {
                ""
            } else {
                strings::get().nothing_found
            };
            return vec![
                div()
                    .pt(spacing * 8.)
                    .text_color(secondary)
                    .child(message)
                    .into_any_element(),
            ];
        }

        let searching = self.sections.len() == 1;
        let headings = [
            strings::get().pinned_heading,
            strings::get().all_programs_heading,
        ];
        let mut children = Vec::new();
        let mut start = 0;
        for (section, &length) in self.sections.iter().enumerate() {
            if length == 0 {
                continue;
            }
            if !searching {
                children.push(
                    div()
                        .w(width)
                        .flex_none()
                        .pt(spacing * 4.)
                        .pb(spacing * 2.)
                        .px(spacing * 3.)
                        .text_size(heading_size)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(headings[section])
                        .into_any_element(),
                );
            }
            for row in grid::rows(&[length], self.columns) {
                let cells: Vec<_> = row.map(|offset| self.cell(start + offset, cx)).collect();
                children.push(
                    div()
                        .w(width)
                        .flex_none()
                        .flex()
                        .children(cells)
                        .into_any_element(),
                );
            }
            start += length;
        }
        children
    }
}

/// Tells the rest of the shell, so that an auto-hiding dock can come back.
fn announce(visible: bool, cx: &mut App) {
    cx.update_default_global(|shell: &mut Shell, _| shell.launcher_visible = visible);
    cx.defer(|cx| {
        if let Some(dock) = shell::dock(cx) {
            let _ = dock.update(cx, |dock, cx| dock.overlay_changed(cx));
        }
    });
}

fn show_location(path: PathBuf, cx: &App) {
    cx.background_executor()
        .spawn(async move {
            if let Err(error) = platform::window_ops::show_in_folder(Path::new(&path)) {
                tracing::warn!(%error, path = %path.display(), "cannot open the folder");
            }
        })
        .detach();
}

/// Writes the launcher's pinned programs to the config, in the background.
pub fn save_pinned(config_path: PathBuf, pinned: Vec<PinnedApp>, cx: &App) {
    cx.background_executor()
        .spawn(async move {
            if let Err(error) = config::update_launcher_pinned(&config_path, pinned) {
                tracing::warn!(%error, "cannot save the launcher's pinned programs");
            }
        })
        .detach();
}

impl Render for LauncherView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let list = self.list(cx);
        let theme = cx.global::<ui::Theme>();
        let rise = theme.launcher_rise;
        let fade = Animation::new(theme.launcher_fade).with_easing(ease_out_quint());

        let search = div()
            .id("search")
            .w(theme.launcher_search_width)
            .h(theme.launcher_search_height)
            .flex_none()
            .child(self.input.clone())
            // A click in the field must not close the launcher.
            .on_click(|_, _, cx| cx.stop_propagation());

        let room = crate::dock::room(cx);
        let content = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(theme.spacing * 12.)
            .pb(px(room.2))
            .pl(px(room.0))
            .pr(px(room.1))
            .gap(theme.spacing * 4.)
            .child(search)
            .child(
                div()
                    .id("programs")
                    .flex_1()
                    .min_h(px(0.))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(list),
            )
            .with_animation(
                ("launcher-open", self.shows),
                fade,
                move |content, progress| content.opacity(progress).top(rise * (1.0 - progress)),
            );

        div()
            .id("launcher")
            .size_full()
            .bg(theme.launcher_bg)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .on_key_down(cx.listener(Self::on_key))
            .on_click(cx.listener(|this, _, _, cx| {
                // A dragged pin released beside the grid is not a click on
                // empty space. GPUI ends the drag after the listeners ran.
                if !cx.has_active_drag() {
                    this.hide(true, cx);
                }
            }))
            .child(content)
    }
}
