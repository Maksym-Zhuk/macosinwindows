use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use config::{AppTarget, SearchConfig};
use gpui::{
    AnyElement, App, AppContext as _, BorrowAppContext as _, ClipboardItem, Context, Entity,
    Focusable as _, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels,
    Render, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    img, px,
};
use platform::file_search::Hit;
use platform::window_ops;
use platform::window_style::SurfaceHandle;
use platform::windows_tracker::WindowId;
use platform::{desktops, power};
use ui::TextInput;

use super::Files;
use super::commands::Command;
use super::results::{self, Action, Group, Item, Program};
use crate::desktop::Desktop;
use crate::launcher::search::alias;
use crate::shell::Shell;
use crate::{notifications, overview, quick_settings, strings};

/// Files asked of the index.
const FILES: usize = 6;
/// Time for the search to leave before what a command opens takes the focus.
const HANDOVER: Duration = Duration::from_millis(150);
/// The computer is put to sleep a moment later, or the key release wakes it.
const SLEEP_DELAY: Duration = Duration::from_millis(500);

const GLYPH_SEARCH: &str = "\u{E721}";
const GLYPH_SETTINGS: &str = "\u{E713}";
const GLYPH_COMMAND: &str = "\u{E756}";
const GLYPH_CALCULATOR: &str = "\u{E8EF}";
const GLYPH_WEB: &str = "\u{E774}";
const GLYPH_FILE: &str = "\u{E7C3}";

pub struct SearchView {
    config: SearchConfig,
    desktop: Entity<Desktop>,
    surface: Option<SurfaceHandle>,
    input: Entity<TextInput>,
    programs: Vec<Program>,
    scanning: bool,
    /// The files found for `files_for`.
    files: Vec<Hit>,
    files_for: String,
    items: Vec<Item>,
    selected: usize,
    /// A command waiting for its second Enter.
    confirming: Option<Command>,
    icons: HashMap<AppTarget, PathBuf>,
    requested: HashSet<AppTarget>,
    scroll: ScrollHandle,
    height: Pixels,
    visible: bool,
    was_active: bool,
    previous: Option<WindowId>,
    _subscriptions: [Subscription; 3],
}

/// The program or file whose icon a result shows.
fn icon_target(action: &Action) -> Option<AppTarget> {
    match action {
        Action::Open(AppTarget::Uri { .. }) => None,
        Action::Open(target) => Some(target.clone()),
        Action::File(path) => Some(AppTarget::Path { path: path.clone() }),
        _ => None,
    }
}

fn glyph(item: &Item) -> &'static str {
    match &item.action {
        Action::Open(AppTarget::Uri { .. }) => GLYPH_SETTINGS,
        Action::Command(_) => GLYPH_COMMAND,
        Action::Copy(_) => GLYPH_CALCULATOR,
        Action::Web(_) => GLYPH_WEB,
        Action::Open(_) | Action::File(_) => GLYPH_FILE,
    }
}

fn in_background(cx: &App, work: impl FnOnce() + Send + 'static) {
    cx.background_executor()
        .spawn(async move { work() })
        .detach();
}

fn launch(target: AppTarget, cx: &App) {
    in_background(cx, move || {
        if let Err(error) = platform::launch::launch(&target) {
            tracing::warn!(%error, ?target, "cannot open");
        }
    });
}

impl SearchView {
    pub fn new(
        config: SearchConfig,
        desktop: Entity<Desktop>,
        found: Entity<Files>,
        surface: Option<SurfaceHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| TextInput::new(strings::get().search_hint, cx));
        let typed = cx.subscribe(&input, |this, _, _: &ui::Changed, cx| {
            this.selected = 0;
            this.confirming = None;
            this.scroll.set_offset(gpui::point(px(0.), px(0.)));
            this.request_files(cx);
            this.rebuild(cx);
        });
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.was_active = true;
            } else if this.was_active {
                this.hide(false, cx);
            }
        });

        let answered = cx.observe(&found, |this, found, cx| {
            let found = found.read(cx);
            // An answer to what has since been typed over is dropped.
            if this.config.files && this.query(cx) == found.query {
                this.files = found.hits.clone();
                this.files_for = found.query.clone();
                this.rebuild(cx);
            }
        });

        let mut this = Self {
            config,
            desktop,
            surface,
            input,
            programs: Vec::new(),
            scanning: false,
            files: Vec::new(),
            files_for: String::new(),
            items: Vec::new(),
            selected: 0,
            confirming: None,
            icons: HashMap::new(),
            requested: HashSet::new(),
            scroll: ScrollHandle::new(),
            height: px(0.),
            visible: false,
            was_active: false,
            previous: None,
            _subscriptions: [typed, activation, answered],
        };
        this.index(cx);
        this
    }

    fn query(&self, cx: &App) -> String {
        self.input.read(cx).text().trim().to_owned()
    }

    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(surface) = self.surface else {
            return;
        };
        self.visible = true;
        self.was_active = false;
        self.selected = 0;
        self.confirming = None;
        self.files.clear();
        self.input.update(cx, |input, cx| input.clear(cx));
        self.rebuild(cx);
        self.index(cx);
        window.focus(&self.input.focus_handle(cx), cx);
        announce(true, cx);
        let theme = cx.global::<ui::Theme>().clone();
        cx.spawn(async move |this, cx| {
            let previous = crate::motion::fade_in(surface, &theme, || surface.show_focused());
            let _ = this.update(cx, |this, _| this.previous = previous);
        })
        .detach();
    }

    /// With `restore` the window that had the focus before gets it back.
    pub fn hide(&mut self, restore: bool, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        self.visible = false;
        announce(false, cx);
        let previous = crate::desktop::refocus_target(self.previous.take().filter(|_| restore), cx);
        let surface = self.surface;
        let theme = cx.global::<ui::Theme>().clone();
        // Window messages must not be sent from inside an update.
        cx.foreground_executor()
            .spawn(async move {
                if let Some(previous) = previous {
                    window_ops::focus(previous);
                }
                if let Some(surface) = surface {
                    crate::motion::fade_out(surface, &theme, move || surface.set_visible(false));
                }
            })
            .detach();
    }

    /// Reads the installed programs again.
    fn index(&mut self, cx: &mut Context<Self>) {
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
                this.programs = found
                    .into_iter()
                    .map(|app| Program {
                        alias: alias(&app.target),
                        name: app.name,
                        target: app.target,
                    })
                    .collect();
                this.rebuild(cx);
            });
        })
        .detach();
    }

    fn request_files(&mut self, cx: &mut Context<Self>) {
        let query = self.query(cx);
        if query != self.files_for {
            self.files.clear();
        }
        if self.config.files {
            platform::file_search::search(query, FILES);
        }
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let query = self.query(cx);
        self.items = results::gather(&query, &self.programs, &self.files, &self.config.web_url);
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
        self.load_icons(cx);
        cx.notify();
    }

    fn load_icons(&mut self, cx: &mut Context<Self>) {
        // Twice the logical size covers scaling up to 200 %.
        let size = f32::from(cx.global::<ui::Theme>().search_icon_size) as u32 * 2;
        let wanted: Vec<AppTarget> = self
            .items
            .iter()
            .filter_map(|item| icon_target(&item.action))
            .filter(|target| self.requested.insert(target.clone()))
            .collect();
        if wanted.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    wanted
                        .into_iter()
                        .filter_map(|target| {
                            let path = platform::icons::app_icon(&target, size).ok()?;
                            Some((target, path))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.icons.extend(loaded);
                cx.notify();
            });
        })
        .detach();
    }

    /// Where the selected result stands among the children of the list, which
    /// has a heading before each group.
    fn child_of_selected(&self) -> usize {
        let mut headings = 0;
        let mut previous = None;
        for item in self.items.iter().take(self.selected + 1) {
            if previous != Some(item.group) {
                headings += 1;
                previous = Some(item.group);
            }
        }
        self.selected + headings
    }

    fn select(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        let count = self.items.len() as isize;
        self.selected = (self.selected as isize + step).rem_euclid(count) as usize;
        self.confirming = None;
        let child = self.child_of_selected();
        // The first result of a group brings its heading with it.
        let heading = child > 0
            && (self.selected == 0
                || self.items[self.selected - 1].group != self.items[self.selected].group);
        self.scroll
            .scroll_to_item(if heading { child - 1 } else { child });
        cx.notify();
    }

    fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(action) = self.items.get(index).map(|item| item.action.clone()) else {
            return;
        };
        match action {
            // Started while the search still has the focus, so that the new
            // program may take it over.
            Action::Open(target) => {
                launch(target, cx);
                self.hide(false, cx);
            }
            Action::File(path) => {
                launch(AppTarget::Path { path }, cx);
                self.hide(false, cx);
            }
            Action::Web(url) => {
                launch(AppTarget::Uri { uri: url }, cx);
                self.hide(false, cx);
            }
            Action::Copy(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.hide(true, cx);
            }
            Action::Command(command) => {
                if command.needs_confirmation() && self.confirming != Some(command) {
                    self.selected = index;
                    self.confirming = Some(command);
                    cx.notify();
                    return;
                }
                self.hide(false, cx);
                self.perform(command, cx);
            }
        }
    }

    /// Shows a program or a file in its folder.
    fn reveal(&mut self, index: usize, cx: &mut Context<Self>) {
        let path = match self.items.get(index).map(|item| &item.action) {
            Some(Action::File(path) | Action::Open(AppTarget::Path { path })) => path.clone(),
            _ => return,
        };
        in_background(cx, move || {
            if let Err(error) = window_ops::show_in_folder(&path) {
                tracing::warn!(%error, "cannot open the folder");
            }
        });
        self.hide(false, cx);
    }

    fn perform(&self, command: Command, cx: &mut Context<Self>) {
        let desktop = self.desktop.clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(HANDOVER).await;
            if command == Command::Sleep {
                cx.background_executor().timer(SLEEP_DELAY).await;
            }
            cx.update(|cx| run(command, &desktop, cx));
        })
        .detach();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => {
                if self.confirming.take().is_some() {
                    cx.notify();
                } else {
                    self.hide(true, cx);
                }
            }
            "up" => self.select(-1, cx),
            "down" | "tab" => self.select(1, cx),
            "enter" if event.keystroke.modifiers.control => self.reveal(self.selected, cx),
            "enter" => self.activate(self.selected, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn row(&self, theme: &ui::Theme, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let item = &self.items[index];
        let size = theme.search_icon_size;
        let picture = match icon_target(&item.action).and_then(|target| self.icons.get(&target)) {
            Some(path) => img(path.clone()).size(size).flex_none().into_any_element(),
            None => div()
                .size(size)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .font_family(ui::ICON_FONT)
                .text_size(theme.search_text_size)
                .child(glyph(item))
                .into_any_element(),
        };
        let asked = matches!(&item.action, Action::Command(c) if self.confirming == Some(*c));
        let detail = if asked {
            strings::get().confirm_again.to_owned()
        } else {
            item.detail.clone()
        };
        let hover_bg = theme.hover_bg;
        let row = div()
            .id(("result", index))
            .h(theme.search_row_height)
            .flex_none()
            .flex()
            .items_center()
            .gap(theme.spacing * 3.)
            .px(theme.spacing * 3.)
            .rounded(theme.radius_button)
            .hover(move |style| style.bg(hover_bg))
            .child(picture)
            .child(
                div()
                    .flex_none()
                    .max_w_2_3()
                    .truncate()
                    .child(item.title.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .text_color(if asked {
                        theme.attention
                    } else {
                        theme.text_secondary
                    })
                    .child(detail),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.activate(index, cx);
            }));
        if index == self.selected {
            row.bg(theme.selected_bg).into_any_element()
        } else {
            row.into_any_element()
        }
    }

    fn list(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut children = Vec::new();
        let mut group: Option<Group> = None;
        for (index, item) in self.items.iter().enumerate() {
            if group != Some(item.group) {
                group = Some(item.group);
                children.push(
                    div()
                        .h(theme.search_heading_height)
                        .flex_none()
                        .flex()
                        .items_end()
                        .px(theme.spacing * 3.)
                        .pb(theme.spacing)
                        .text_color(theme.text_secondary)
                        .child(item.group.heading())
                        .into_any_element(),
                );
            }
            children.push(self.row(theme, index, cx));
        }
        children
    }

    /// The window's height for what it shows.
    fn content_height(&self, theme: &ui::Theme) -> Pixels {
        if self.items.is_empty() {
            return theme.search_field_height;
        }
        let mut headings = 0;
        let mut previous = None;
        for item in &self.items {
            if previous != Some(item.group) {
                headings += 1;
                previous = Some(item.group);
            }
        }
        let list = theme.search_row_height * self.items.len() as f32
            + theme.search_heading_height * headings as f32
            + theme.spacing * 4.;
        theme.search_field_height + list.min(theme.search_max_list)
    }
}

/// Does what a command of the search says.
fn run(command: Command, desktop: &Entity<Desktop>, cx: &mut App) {
    let end_session = |action, cx: &App| {
        in_background(cx, move || {
            if let Err(error) = power::run(action) {
                tracing::warn!(%error, ?action, "cannot end the session");
            }
        });
    };
    match command {
        Command::NewDesktop => desktops::create(),
        Command::CloseDesktop => {
            let state = &desktop.read(cx).desktops;
            if let Some(current) = state.desktops.get(state.current) {
                desktops::remove(current.id);
            }
        }
        Command::DarkTheme | Command::LightTheme => {
            let dark = command == Command::DarkTheme;
            in_background(cx, move || {
                if let Err(error) = platform::theme::set_dark(dark) {
                    tracing::warn!(%error, "cannot change the theme");
                }
            });
        }
        Command::Overview => overview::toggle(cx),
        Command::ShowDesktop => in_background(cx, || {
            if let Err(error) = window_ops::toggle_desktop() {
                tracing::warn!(%error, "cannot show the desktop");
            }
        }),
        Command::QuickSettings => quick_settings::toggle(cx),
        Command::Notifications => notifications::toggle(cx),
        Command::ShellSettings => crate::settings::open(cx),
        Command::TaskManager => launch(
            AppTarget::Path {
                path: power::system_program("Taskmgr.exe"),
            },
            cx,
        ),
        Command::Sleep => in_background(cx, power::sleep),
        Command::Lock => in_background(cx, || {
            if let Err(error) = power::lock() {
                tracing::warn!(%error, "cannot lock");
            }
        }),
        Command::Restart => end_session(power::Action::Restart, cx),
        Command::ShutDown => end_session(power::Action::Shutdown, cx),
        Command::SignOut => end_session(power::Action::SignOut, cx),
    }
}

/// Tells the rest of the shell.
fn announce(visible: bool, cx: &mut App) {
    cx.update_default_global(|shell: &mut Shell, _| shell.search_visible = visible);
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let theme = cx.global::<ui::Theme>().clone();
        let height = self.content_height(&theme);
        if height != self.height {
            self.height = height;
            if let Some(surface) = self.surface {
                let width = theme.search_width;
                // Window messages must not be sent from inside an update.
                cx.foreground_executor()
                    .spawn(async move { surface.resize(width.into(), height.into()) })
                    .detach();
            }
        }
        let list = self.list(&theme, cx);

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.flyout_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_panel)
            .font_family(theme.font.clone())
            .text_size(theme.search_text_size)
            .text_color(theme.text)
            .on_key_down(cx.listener(Self::on_key))
            .child(
                div()
                    .h(theme.search_field_height)
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(theme.spacing * 2.)
                    .px(theme.spacing * 3.)
                    .child(
                        div()
                            .font_family(ui::ICON_FONT)
                            .text_color(theme.text_secondary)
                            .child(GLYPH_SEARCH),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h(theme.launcher_search_height)
                            .child(self.input.clone()),
                    ),
            )
            .child(
                div()
                    .id("results")
                    .flex_1()
                    .min_h(px(0.))
                    .flex()
                    .flex_col()
                    .px(theme.spacing * 2.)
                    .pb(theme.spacing * 2.)
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .text_size(theme.text_size)
                    .children(list),
            )
    }
}
