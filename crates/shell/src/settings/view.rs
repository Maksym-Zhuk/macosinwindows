use std::path::PathBuf;

use config::{
    Accent, Animations, ClickActive, ClickMany, Config, DateStyle, DockPosition, Indicator,
    Language, Panels, Sensitivity, ThemeChoice,
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, AppContext as _, Context, Div, Entity, FocusHandle,
    Focusable as _, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render,
    Rgba, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    ease_out_quint, px, rgb,
};
use platform::hotkeys::Binding;
use platform::window_style::SurfaceHandle;
use ui::{TextInput, choice, toggle};

use super::items::{Field, PAGES, Page, Setting, Touch, action_name, next_action, value};
use crate::shortcuts::{self, Id};
use crate::{strings, surfaces};

/// What a shortcut that was just recorded ran into.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Notice {
    /// Another action has it; replacing takes it from there.
    Taken { shortcut: Binding, with: Id },
    /// Windows answers to it as well.
    Windows,
    /// The numbered desktops need a digit.
    Digit,
}

/// Why a typed value cannot be saved.
fn mistake(field: Field, text: &str) -> Option<&'static str> {
    match field {
        Field::WebAddress => {
            let valid = (text.starts_with("https://") || text.starts_with("http://"))
                && text.contains("{}");
            (!valid).then_some(strings::get().web_address_invalid)
        }
    }
}

/// Keeps the window's title bar and Mica in step with the shell's theme.
fn follow_dark(surface: Option<SurfaceHandle>, cx: &mut Context<SettingsView>) {
    let Some(surface) = surface else {
        return;
    };
    let dark = cx.global::<ui::Theme>().dark;
    // Changing it sends messages back to the window: outside any update.
    cx.foreground_executor()
        .spawn(async move { surface.set_dark(dark) })
        .detach();
}

/// How long the window waits for a shortcut to be pressed.
const RECORD_TIME: std::time::Duration = std::time::Duration::from_secs(10);

/// Time the shell waits after the window has gone before the dock looks again.
const GONE_SETTLE: std::time::Duration = std::time::Duration::from_millis(250);

pub struct SettingsView {
    _theme: Subscription,
    _appearance: Subscription,
    _activation: Subscription,
    _release: Subscription,
    _search: Subscription,
    path: PathBuf,
    config: Config,
    autostart: bool,
    page: Page,
    /// Counts page changes, so that each page fades in.
    shows: u64,
    fields: Vec<(Field, Entity<TextInput>)>,
    /// The action whose shortcut is being recorded.
    recording: Option<Id>,
    /// What the last recorded shortcut ran into.
    notice: Option<(Id, Notice)>,
    /// The field that was last refused, and why.
    refused: Option<(Field, &'static str)>,
    /// The page whose reset waits for a second click.
    reset_armed: Option<Page>,
    search: Entity<TextInput>,
    /// What is searched for, in lower case; empty shows the page.
    query: String,
    focus: FocusHandle,
}

impl SettingsView {
    pub fn new(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = config::load_or_init(&path)
            .inspect_err(|error| tracing::warn!(%error, "cannot read the settings"))
            .unwrap_or_default();
        let surface = SurfaceHandle::of(window)
            .inspect_err(|error| tracing::warn!(%error, "cannot style the settings"))
            .ok();
        follow_dark(surface, cx);
        let theme = cx.observe_global::<ui::Theme>(move |_, cx| follow_dark(surface, cx));
        // GPUI sets the title bar back to Windows' own look when that changes.
        let appearance = cx.observe_window_appearance(window, move |_, _, cx| {
            follow_dark(surface, cx);
        });
        // The dock must know whether this window is the one in front: the shell's
        // own windows send the tracker no events.
        let activation = cx.observe_window_activation(window, |_, _, _| {
            platform::windows_tracker::refresh();
        });
        // The same when the window is closed.
        let release = cx.on_release(|_, cx| {
            cx.background_executor()
                .spawn(async {
                    std::thread::sleep(GONE_SETTLE);
                    platform::windows_tracker::refresh();
                })
                .detach();
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut shown = config.clone();
        let fields = [Field::WebAddress]
            .into_iter()
            .map(|field| {
                let input = cx.new(|cx| TextInput::new(strings::get().shortcut_example, cx));
                let text = value(&mut shown, field).clone();
                input.update(cx, |input, cx| input.set_text(text, cx));
                (field, input)
            })
            .collect();
        let search = cx.new(|cx| TextInput::new(strings::get().search_settings, cx));
        let typed = cx.subscribe(&search, |this, input, _: &ui::Changed, cx| {
            this.query = input.read(cx).text().trim().to_lowercase();
            cx.notify();
        });
        Self {
            _theme: theme,
            _appearance: appearance,
            _activation: activation,
            _release: release,
            _search: typed,
            autostart: platform::autostart::is_enabled(),
            path,
            config,
            page: Page::General,
            shows: 0,
            fields,
            recording: None,
            notice: None,
            refused: None,
            reset_armed: None,
            search,
            query: String::new(),
            focus,
        }
    }

    /// Shows a config that was changed in the file, in its language.
    pub fn reload(&mut self, config: &Config, window: &mut Window, cx: &mut Context<Self>) {
        window.set_window_title(strings::get().settings_title);
        self.refused = None;
        let mut shown = config.clone();
        for (field, input) in &self.fields {
            let placeholder = strings::get().shortcut_example;
            input.update(cx, |input, cx| input.set_placeholder(placeholder, cx));
            let text = value(&mut shown, *field).clone();
            // What is being typed stays unless the file has a new value.
            if *value(&mut self.config, *field) != text {
                input.update(cx, |input, cx| input.set_text(text, cx));
            }
        }
        let placeholder = strings::get().search_settings;
        self.search
            .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        self.config = shown;
        cx.notify();
    }

    /// Writes one change to the file and has the shell take it over at once.
    fn change(&mut self, change: impl Fn(&mut Config), cx: &mut Context<Self>) {
        change(&mut self.config);
        // Read again before writing: the dock saves its pins to the same file.
        match config::update(&self.path, |config| change(config)) {
            // Outside this update: the shell may reach back into this window.
            Ok(saved) => cx.defer(move |cx| surfaces::apply(saved, cx)),
            Err(error) => tracing::warn!(%error, "cannot save the settings"),
        }
        cx.notify();
    }

    fn input(&self, field: Field) -> Option<&Entity<TextInput>> {
        self.fields
            .iter()
            .find(|(known, _)| *known == field)
            .map(|(_, input)| input)
    }

    /// Saves the field the keyboard is in.
    fn submit(&mut self, window: &Window, cx: &mut Context<Self>) {
        let focused = self
            .fields
            .iter()
            .find(|(_, input)| input.focus_handle(cx).is_focused(window))
            .map(|(field, input)| (*field, input.read(cx).text().trim().to_owned()));
        let Some((field, text)) = focused else {
            return;
        };
        match mistake(field, &text) {
            Some(why) => {
                self.refused = Some((field, why));
                cx.notify();
            }
            None => {
                self.refused = None;
                self.change(move |config| value(config, field).clone_from(&text), cx);
            }
        }
    }

    fn toggle_autostart(&mut self, cx: &mut Context<Self>) {
        let wanted = !self.autostart;
        match platform::autostart::set_enabled(wanted) {
            Ok(()) => self.autostart = wanted,
            Err(error) => tracing::warn!(%error, "cannot change the autostart"),
        }
        cx.notify();
    }

    /// Puts a page back to the defaults, after a second click.
    fn reset_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.reset_armed != Some(page) {
            self.reset_armed = Some(page);
            cx.notify();
            return;
        }
        self.reset_armed = None;
        self.refused = None;
        self.change(move |config| page.reset(config), cx);
        // The fields keep what was typed unless told otherwise.
        let mut shown = self.config.clone();
        for (field, input) in &self.fields {
            let text = value(&mut shown, *field).clone();
            input.update(cx, |input, cx| input.set_text(text, cx));
        }
    }

    fn open_config(&self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        cx.background_executor()
            .spawn(async move {
                let notepad = platform::power::system_program("notepad.exe");
                if let Err(error) = std::process::Command::new(notepad).arg(&path).spawn() {
                    tracing::warn!(%error, "cannot open the settings file");
                }
            })
            .detach();
    }

    /// A card with a name and its explanation on the left and a control on the
    /// right.
    fn row(
        theme: &ui::Theme,
        name: &'static str,
        hint: Option<&'static str>,
        control: impl IntoElement,
    ) -> AnyElement {
        let text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .child(name)
            .children(hint.map(|hint| {
                div()
                    .text_size(theme.text_size)
                    .text_color(theme.text_secondary)
                    .child(hint)
            }));
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(theme.spacing * 4.)
            .min_h(theme.quick_tile_height)
            .py(theme.spacing * 2.)
            .px(theme.spacing * 4.)
            .rounded(theme.radius_button)
            .bg(theme.placeholder_bg)
            .child(text)
            .child(div().flex_none().child(control))
            .into_any_element()
    }

    fn switch(
        &self,
        theme: &ui::Theme,
        setting: Setting,
        on: bool,
        change: fn(&mut Config, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = SharedString::from(format!("{setting:?}"));
        let control = toggle(theme, id, on).on_click(cx.listener(move |this, _, _, cx| {
            this.change(move |config| change(config, !on), cx);
        }));
        Self::row(
            theme,
            setting.name(strings::get()),
            setting.hint(strings::get()),
            control,
        )
    }

    /// A number with buttons to lower and raise it.
    fn stepper(
        &self,
        theme: &ui::Theme,
        setting: Setting,
        current: f32,
        (low, high, step): (f32, f32, f32),
        change: fn(&mut Config, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("{setting:?}");
        let button = |label: &'static str, target: f32, cx: &mut Context<Self>| {
            let target = target.clamp(low, high);
            choice(
                theme,
                SharedString::from(format!("{id}{label}")),
                label,
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.change(move |config| change(config, target), cx);
            }))
        };
        let lower = button("\u{2212}", current - step, cx);
        let raise = button("+", current + step, cx);
        let control = div()
            .flex()
            .items_center()
            .gap(theme.spacing * 2.)
            .child(lower)
            .child(
                div()
                    .w(theme.spacing * 10.)
                    .flex()
                    .justify_center()
                    .child(format!("{current:.0}")),
            )
            .child(raise);
        Self::row(theme, setting.name(strings::get()), None, control)
    }

    /// A row of buttons, the current one filled.
    fn choose<T: Copy + PartialEq + 'static>(
        &self,
        theme: &ui::Theme,
        setting: Setting,
        options: &[(T, &'static str)],
        current: T,
        set: fn(&mut Config, T),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("{setting:?}");
        let buttons: Vec<_> = options
            .iter()
            .map(|&(option, label)| {
                choice(
                    theme,
                    SharedString::from(format!("{id}-{label}")),
                    label,
                    current == option,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change(move |config| set(config, option), cx);
                }))
            })
            .collect();
        let control = div().flex().gap(theme.spacing).children(buttons);
        Self::row(
            theme,
            setting.name(strings::get()),
            setting.hint(strings::get()),
            control,
        )
    }

    /// Waits for the shortcut the user presses for an action.
    fn start_recording(&mut self, id: Id, cx: &mut Context<Self>) {
        self.recording = Some(id);
        self.notice = None;
        let view = cx.weak_entity();
        shortcuts::record(cx, move |binding, cx| {
            let _ = view.update(cx, |this, cx| this.recorded(id, binding, cx));
        });
        // Nobody presses anything: it ends by itself.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RECORD_TIME).await;
            let _ = this.update(cx, |this, cx| {
                if this.recording == Some(id) {
                    this.recording = None;
                    shortcuts::stop_recording(cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The user pressed a shortcut for an action, or Escape.
    fn recorded(&mut self, id: Id, binding: Option<Binding>, cx: &mut Context<Self>) {
        self.recording = None;
        let Some(binding) = binding else {
            cx.notify();
            return;
        };
        let text = binding.to_string();
        if id == Id::DesktopNumber {
            // Only the modifiers are kept; the digits come with them.
            let digit = text
                .rsplit_once('+')
                .filter(|(_, key)| key.len() == 1 && key.chars().all(|c| ('1'..='9').contains(&c)));
            let Some((prefix, _)) = digit else {
                self.notice = Some((id, Notice::Digit));
                cx.notify();
                return;
            };
            let prefix = prefix.to_owned();
            if let Some(with) = shortcuts::taken_by(&self.config, binding, id) {
                self.notice = Some((
                    id,
                    Notice::Taken {
                        shortcut: binding,
                        with,
                    },
                ));
            } else {
                self.change(move |config| shortcuts::add(config, id, &prefix), cx);
            }
            return;
        }
        if let Some(with) = shortcuts::taken_by(&self.config, binding, id) {
            self.notice = Some((
                id,
                Notice::Taken {
                    shortcut: binding,
                    with,
                },
            ));
            cx.notify();
            return;
        }
        self.notice = shortcuts::windows_uses(binding).then_some((id, Notice::Windows));
        self.change(move |config| shortcuts::add(config, id, &text), cx);
    }

    /// The row of an action with its shortcuts as plaques.
    fn keys_row(
        &self,
        theme: &ui::Theme,
        setting: Setting,
        id: Id,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let text = strings::get();
        let raw = shortcuts::text(&self.config, id).trim().to_owned();
        let tokens: Vec<(String, String)> = if id == Id::DesktopNumber {
            (!raw.is_empty())
                .then(|| (format!("{raw}+1…9"), raw.clone()))
                .into_iter()
                .collect()
        } else {
            config::shortcuts(&raw)
                .map(|token| (token.to_owned(), token.to_owned()))
                .collect()
        };
        let hover_bg = theme.hover_bg;
        let plaque = || {
            div()
                .h(theme.spacing * 7.)
                .flex()
                .items_center()
                .gap(theme.spacing)
                .px(theme.spacing * 2.)
                .rounded(theme.radius_control)
                .bg(theme.placeholder_bg)
        };
        let mut chips: Vec<AnyElement> = tokens
            .into_iter()
            .enumerate()
            .map(|(index, (shown, token))| {
                let cross = div()
                    .id(("key-remove", id as usize * 8 + index))
                    .size(theme.spacing * 5.)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius_control)
                    .font_family(ui::ICON_FONT)
                    .hover(move |style| style.bg(hover_bg))
                    .child(ui::glyph::CANCEL)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.notice = None;
                        let token = token.clone();
                        this.change(move |config| shortcuts::remove(config, id, &token), cx);
                    }));
                plaque().child(shown).child(cross).into_any_element()
            })
            .collect();
        if self.recording == Some(id) {
            chips.push(
                plaque()
                    .border_1()
                    .border_color(theme.accent)
                    .child(text.key_press)
                    .into_any_element(),
            );
        } else if id != Id::DesktopNumber || raw.is_empty() {
            chips.push(
                plaque()
                    .id(("key-add", id as usize))
                    .hover(move |style| style.bg(hover_bg))
                    .font_family(ui::ICON_FONT)
                    .child(ui::glyph::ADD)
                    .on_click(cx.listener(move |this, _, _, cx| this.start_recording(id, cx)))
                    .into_any_element(),
            );
        }
        let default = shortcuts::def_of(id).default;
        if raw != default {
            chips.push(
                plaque()
                    .id(("key-default", id as usize))
                    .hover(move |style| style.bg(hover_bg))
                    .text_color(theme.text_secondary)
                    .child(text.key_default)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.notice = None;
                        this.change(
                            move |config| *shortcuts::text_mut(config, id) = default.to_owned(),
                            cx,
                        );
                    }))
                    .into_any_element(),
            );
        }
        let control = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(theme.spacing * 2.)
            .max_w(theme.settings_field_width * 1.4)
            .opacity(if shortcuts::active(&self.config, id) {
                1.0
            } else {
                0.5
            })
            .children(chips);
        let mut rows = vec![Self::row(
            theme,
            setting.name(text),
            setting.hint(text),
            control,
        )];
        if let Some((noticed, notice)) = &self.notice
            && *noticed == id
        {
            rows.push(self.notice_row(theme, id, notice, cx));
        }
        rows
    }

    fn notice_row(
        &self,
        theme: &ui::Theme,
        id: Id,
        notice: &Notice,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = strings::get();
        let (message, replace) = match notice {
            Notice::Taken { shortcut, with } => (
                strings::key_taken(shortcuts::label(*with, text)),
                Some((*shortcut, *with)),
            ),
            Notice::Windows => (text.key_windows.to_owned(), None),
            Notice::Digit => (text.key_digit.to_owned(), None),
        };
        let hover_bg = theme.hover_bg;
        div()
            .px(theme.spacing * 4.)
            .flex()
            .items_center()
            .gap(theme.spacing * 3.)
            .text_color(theme.attention)
            .child(message)
            .children(replace.map(|(shortcut, with)| {
                div()
                    .id(("key-replace", id as usize))
                    .px(theme.spacing * 2.)
                    .rounded(theme.radius_control)
                    .bg(theme.placeholder_bg)
                    .text_color(theme.text)
                    .hover(move |style| style.bg(hover_bg))
                    .child(text.key_replace)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.notice = None;
                        let spelled = shortcut.to_string();
                        this.change(
                            move |config| {
                                shortcuts::remove_binding(config, with, shortcut);
                                if id == Id::DesktopNumber {
                                    let prefix = spelled.rsplit_once('+').map_or("", |(p, _)| p);
                                    shortcuts::add(config, id, prefix);
                                } else {
                                    shortcuts::add(config, id, &spelled);
                                }
                            },
                            cx,
                        );
                    }))
            }))
            .into_any_element()
    }

    /// A text setting with its own field.
    fn field(&self, theme: &ui::Theme, setting: Setting, field: Field) -> Vec<AnyElement> {
        let control = div()
            .w(theme.settings_field_width)
            .h(theme.launcher_search_height)
            .flex_none()
            .children(self.input(field).cloned());
        let mut rows = vec![Self::row(
            theme,
            setting.name(strings::get()),
            setting.hint(strings::get()),
            control,
        )];
        if let Some((refused, why)) = self.refused
            && refused == field
        {
            rows.push(
                div()
                    .px(theme.spacing * 4.)
                    .text_color(theme.attention)
                    .child(why)
                    .into_any_element(),
            );
        }
        rows
    }

    /// The choice of the dock's monitor, offered when there are several.
    fn monitors(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let count = platform::monitors::all().len() as u32;
        let chosen = self.config.dock.monitor.clamp(1, count.max(1));
        let buttons: Vec<_> = (1..=count)
            .map(|number| {
                let label = if number == 1 {
                    SharedString::from(strings::get().primary_monitor)
                } else {
                    SharedString::from(number.to_string())
                };
                choice(theme, ("monitor", number as usize), label, chosen == number).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.change(move |config| config.dock.monitor = number, cx);
                    }),
                )
            })
            .collect();
        Self::row(
            theme,
            strings::get().dock_monitor,
            None,
            div().flex().gap(theme.spacing).children(buttons),
        )
    }

    /// The accent: Windows' own, or a colour to pick.
    fn accents(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.config.appearance.accent;
        let buttons: Vec<AnyElement> = Accent::ALL
            .into_iter()
            .enumerate()
            .map(|(index, accent)| {
                let set = cx.listener(move |this, _, _, cx| {
                    this.change(move |config| config.appearance.accent = accent, cx);
                });
                match accent.color() {
                    None => choice(
                        theme,
                        ("accent", index),
                        strings::get().as_windows,
                        chosen == accent,
                    )
                    .on_click(set)
                    .into_any_element(),
                    Some(color) => {
                        let swatch: Rgba = rgb(color);
                        let ring = if chosen == accent {
                            theme.text
                        } else {
                            gpui::transparent_black()
                        };
                        div()
                            .id(("accent", index))
                            .size(theme.switch_height)
                            .flex_none()
                            .rounded(theme.switch_height / 2.)
                            .bg(swatch)
                            .border_2()
                            .border_color(ring)
                            .on_click(set)
                            .into_any_element()
                    }
                }
            })
            .collect();
        Self::row(
            theme,
            Setting::Accent.name(strings::get()),
            Setting::Accent.hint(strings::get()),
            div()
                .flex()
                .items_center()
                .gap(theme.spacing * 2.)
                .children(buttons),
        )
    }

    /// A button that moves to the next action of a gesture.
    fn gesture(
        &self,
        theme: &ui::Theme,
        setting: Setting,
        touch: Touch,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = *touch.slot(&mut self.config.clone());
        let next = next_action(current, touch.choices());
        let button = choice(
            theme,
            SharedString::from(format!("{setting:?}")),
            action_name(current, strings::get()),
            current != config::GestureAction::None,
        )
        .min_w(theme.settings_field_width / 2.)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.change(move |config| *touch.slot(config) = next, cx);
        }));
        Self::row(theme, setting.name(strings::get()), None, button)
    }

    /// The row or rows of one setting.
    fn setting(
        &self,
        theme: &ui::Theme,
        setting: Setting,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let text = strings::get();
        let config = &self.config;
        let row = match setting {
            Setting::Language => self.choose(
                theme,
                setting,
                &[
                    (Language::Uk, text.language_uk),
                    (Language::En, text.language_en),
                    (Language::System, text.as_windows),
                ],
                config.general.language,
                |config, language| config.general.language = language,
                cx,
            ),
            Setting::Autostart => {
                let control = toggle(theme, "autostart", self.autostart)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_autostart(cx)));
                Self::row(theme, text.autostart, None, control)
            }
            Setting::HideTaskbar => self.switch(
                theme,
                setting,
                config.dock.replace_taskbar,
                |config, on| config.dock.replace_taskbar = on,
                cx,
            ),
            Setting::ConfigFile => {
                let open = choice(theme, "open-config", text.open_config, false)
                    .on_click(cx.listener(|this, _, _, cx| this.open_config(cx)));
                Self::row(theme, "config.toml", None, open)
            }
            Setting::Restart => {
                let restart = choice(theme, "restart-shell", text.restart_button, false)
                    .on_click(cx.listener(|_, _, _, cx| crate::restart(cx)));
                Self::row(theme, text.restart_name, None, restart)
            }
            Setting::Theme => self.choose(
                theme,
                setting,
                &[
                    (ThemeChoice::System, text.as_windows),
                    (ThemeChoice::Light, text.theme_light),
                    (ThemeChoice::Dark, text.theme_dark),
                ],
                config.general.theme,
                |config, choice| config.general.theme = choice,
                cx,
            ),
            Setting::Accent => self.accents(theme, cx),
            Setting::Panels => self.choose(
                theme,
                setting,
                &[
                    (Panels::Clear, text.panels_clear),
                    (Panels::Normal, text.panels_normal),
                    (Panels::Dense, text.panels_dense),
                    (Panels::Solid, text.panels_solid),
                ],
                config.appearance.panels,
                |config, panels| config.appearance.panels = panels,
                cx,
            ),
            Setting::Animations => self.choose(
                theme,
                setting,
                &[
                    (Animations::Off, text.motion_off),
                    (Animations::Fast, text.motion_fast),
                    (Animations::Normal, text.motion_normal),
                    (Animations::Slow, text.motion_slow),
                ],
                config.appearance.animations,
                |config, speed| config.appearance.animations = speed,
                cx,
            ),
            Setting::DockIconSize => self.stepper(
                theme,
                setting,
                config.dock.icon_size,
                (24.0, 64.0, 4.0),
                |config, size| {
                    config.dock.icon_size = size;
                    // An icon never outgrows its slot.
                    config.dock.slot_size = config.dock.slot_size.max(size + 8.0);
                },
                cx,
            ),
            Setting::DockSlot => self.stepper(
                theme,
                setting,
                config.dock.slot_size,
                (config.dock.icon_size + 8.0, 80.0, 4.0),
                |config, size| config.dock.slot_size = size,
                cx,
            ),
            Setting::DockMargin => self.stepper(
                theme,
                setting,
                config.dock.margin,
                (0.0, 24.0, 2.0),
                |config, margin| config.dock.margin = margin,
                cx,
            ),
            Setting::DockPosition => self.choose(
                theme,
                setting,
                &[
                    (DockPosition::Bottom, text.pos_bottom),
                    (DockPosition::Left, text.pos_left),
                    (DockPosition::Right, text.pos_right),
                ],
                config.dock.position,
                |config, position| config.dock.position = position,
                cx,
            ),
            Setting::DockThumbnails => self.switch(
                theme,
                setting,
                config.dock.thumbnails,
                |config, on| config.dock.thumbnails = on,
                cx,
            ),
            Setting::DockMagnify => self.switch(
                theme,
                setting,
                config.dock.magnification,
                |config, on| config.dock.magnification = on,
                cx,
            ),
            Setting::DockMagnified => self.stepper(
                theme,
                setting,
                config.dock.magnified_size,
                // As small as the icon itself: then nothing grows.
                (config.dock.icon_size, 96.0, 2.0),
                |config, size| config.dock.magnified_size = size,
                cx,
            ),
            Setting::DockMagnifySpeed => self.choose(
                theme,
                setting,
                &[
                    (40, "40 ms"),
                    (90, "90 ms"),
                    (150, "150 ms"),
                    (250, "250 ms"),
                ],
                config.dock.magnify_ms,
                |config, time| config.dock.magnify_ms = time,
                cx,
            ),
            Setting::DockAutoHide => self.switch(
                theme,
                setting,
                config.dock.auto_hide,
                |config, on| config.dock.auto_hide = on,
                cx,
            ),
            Setting::DockMonitor => self.monitors(theme, cx),
            Setting::DockBin => self.switch(
                theme,
                setting,
                config.dock.show_bin,
                |config, on| config.dock.show_bin = on,
                cx,
            ),
            Setting::Tooltips => self.switch(
                theme,
                setting,
                config.dock.tooltips,
                |config, on| config.dock.tooltips = on,
                cx,
            ),
            Setting::TooltipDelay => self.choose(
                theme,
                setting,
                &[
                    (0, text.instant),
                    (300, "0.3 s"),
                    (500, "0.5 s"),
                    (800, "0.8 s"),
                ],
                config.dock.tooltip_delay_ms,
                |config, delay| config.dock.tooltip_delay_ms = delay,
                cx,
            ),
            Setting::ClickActive => self.choose(
                theme,
                setting,
                &[
                    (ClickActive::Minimize, text.click_minimize),
                    (ClickActive::Nothing, text.click_nothing),
                ],
                config.dock.click_active,
                |config, click| config.dock.click_active = click,
                cx,
            ),
            Setting::ClickMany => self.choose(
                theme,
                setting,
                &[
                    (ClickMany::Cycle, text.click_cycle),
                    (ClickMany::Windows, text.app_windows),
                ],
                config.dock.click_many,
                |config, click| config.dock.click_many = click,
                cx,
            ),
            Setting::TopBar => self.switch(
                theme,
                setting,
                config.topbar.enabled,
                |config, on| config.topbar.enabled = on,
                cx,
            ),
            Setting::BarAutoHide => self.switch(
                theme,
                setting,
                config.topbar.auto_hide,
                |config, on| config.topbar.auto_hide = on,
                cx,
            ),
            Setting::BarLayout => self.switch(
                theme,
                setting,
                config.topbar.layout,
                |config, on| config.topbar.layout = on,
                cx,
            ),
            Setting::BarNetwork => self.switch(
                theme,
                setting,
                config.topbar.network,
                |config, on| config.topbar.network = on,
                cx,
            ),
            Setting::BarVolume => self.switch(
                theme,
                setting,
                config.topbar.volume,
                |config, on| config.topbar.volume = on,
                cx,
            ),
            Setting::BarBattery => self.switch(
                theme,
                setting,
                config.topbar.battery,
                |config, on| config.topbar.battery = on,
                cx,
            ),
            Setting::BarTray => self.switch(
                theme,
                setting,
                config.topbar.tray,
                |config, on| config.topbar.tray = on,
                cx,
            ),
            Setting::BarBluetooth => self.choose(
                theme,
                setting,
                &[
                    (Indicator::Auto, text.when_connected),
                    (Indicator::Always, text.always),
                    (Indicator::Never, text.never),
                ],
                config.topbar.bluetooth,
                |config, shown| config.topbar.bluetooth = shown,
                cx,
            ),
            Setting::BarQuick => self.switch(
                theme,
                setting,
                config.topbar.quick_settings,
                |config, on| config.topbar.quick_settings = on,
                cx,
            ),
            Setting::BarDate => self.choose(
                theme,
                setting,
                &[
                    (DateStyle::Short, text.date_short),
                    (DateStyle::Numeric, text.date_numeric),
                    (DateStyle::Hidden, text.date_hidden),
                ],
                config.topbar.date,
                |config, style| config.topbar.date = style,
                cx,
            ),
            Setting::BarSeconds => self.switch(
                theme,
                setting,
                config.topbar.seconds,
                |config, on| config.topbar.seconds = on,
                cx,
            ),
            Setting::WinKey => self.switch(
                theme,
                setting,
                config.launcher.capture_win_key,
                |config, on| config.launcher.capture_win_key = on,
                cx,
            ),
            Setting::LauncherColumns => self.choose(
                theme,
                setting,
                &[
                    (0, text.auto),
                    (4, "4"),
                    (5, "5"),
                    (6, "6"),
                    (7, "7"),
                    (8, "8"),
                    (10, "10"),
                    (12, "12"),
                ],
                config.launcher.columns,
                |config, columns| config.launcher.columns = columns,
                cx,
            ),
            Setting::LauncherIcons => self.choose(
                theme,
                setting,
                &[(32, "32"), (48, "48"), (64, "64")],
                config.launcher.icon_size,
                |config, size| config.launcher.icon_size = size,
                cx,
            ),
            Setting::Gestures => self.switch(
                theme,
                setting,
                config.gestures.enabled,
                |config, on| config.gestures.enabled = on,
                cx,
            ),
            Setting::GestureHint => self.switch(
                theme,
                setting,
                config.gestures.hint,
                |config, on| config.gestures.hint = on,
                cx,
            ),
            Setting::Sensitivity => self.choose(
                theme,
                setting,
                &[
                    (Sensitivity::Low, text.sensitivity_low),
                    (Sensitivity::Normal, text.sensitivity_normal),
                    (Sensitivity::High, text.sensitivity_high),
                ],
                config.gestures.sensitivity,
                |config, sensitivity| config.gestures.sensitivity = sensitivity,
                cx,
            ),
            Setting::Gesture(touch) => self.gesture(theme, setting, touch, cx),
            Setting::KeysExtended => self.switch(
                theme,
                setting,
                config.hotkeys.extended,
                |config, on| config.hotkeys.extended = on,
                cx,
            ),
            Setting::Key(id) => return self.keys_row(theme, setting, id, cx),
            Setting::Files => self.switch(
                theme,
                setting,
                config.search.files,
                |config, on| config.search.files = on,
                cx,
            ),
            Setting::WebAddress => return self.field(theme, setting, Field::WebAddress),
        };
        vec![row]
    }

    fn heading(theme: &ui::Theme, title: &'static str) -> Div {
        div()
            .flex_none()
            .pt(theme.spacing * 2.)
            .text_color(theme.text_secondary)
            .child(title)
    }

    /// What the content shows: the settings of the page, or what the search
    /// found, page by page.
    fn content(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let monitors = platform::monitors::all().len();
        let text = strings::get();
        let mut rows = Vec::new();
        if self.query.is_empty() {
            rows.extend(
                self.page
                    .note(text)
                    .map(|note| Self::note(theme, note).into_any_element()),
            );
            for setting in Setting::all()
                .into_iter()
                .filter(|setting| setting.page() == self.page && setting.applies(monitors))
            {
                rows.extend(self.setting(theme, setting, cx));
            }
            rows.push(self.reset_row(theme, cx));
            return rows;
        }
        let found: Vec<Setting> = Setting::all()
            .into_iter()
            .filter(|setting| setting.applies(monitors) && setting.matches(&self.query))
            .collect();
        for page in PAGES {
            let mut here = found
                .iter()
                .filter(|setting| setting.page() == page)
                .peekable();
            if here.peek().is_none() {
                continue;
            }
            rows.push(Self::heading(theme, page.title(text)).into_any_element());
            for setting in here {
                rows.extend(self.setting(theme, *setting, cx));
            }
        }
        if rows.is_empty() {
            rows.push(Self::note(theme, text.nothing_found).into_any_element());
        }
        rows
    }

    fn note(theme: &ui::Theme, note: &'static str) -> Div {
        div()
            .flex_none()
            .px(theme.spacing * 4.)
            .text_color(theme.text_secondary)
            .child(note)
    }

    /// The button that puts the page back to the defaults; the second click
    /// does it.
    fn reset_row(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let page = self.page;
        let armed = self.reset_armed == Some(page);
        let label = if armed {
            strings::get().reset_sure
        } else {
            strings::get().reset_page
        };
        div()
            .flex()
            .flex_none()
            .pt(theme.spacing * 2.)
            .child(
                choice(theme, "reset", label, armed)
                    .on_click(cx.listener(move |this, _, _, cx| this.reset_page(page, cx))),
            )
            .into_any_element()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let theme = cx.global::<ui::Theme>().clone();
        let content = self.content(&theme, cx);
        let text = strings::get();
        let title = if self.query.is_empty() {
            self.page.title(text)
        } else {
            text.search_settings
        };
        let hover_bg = theme.hover_bg;
        let navigation: Vec<_> = PAGES
            .into_iter()
            .enumerate()
            .map(|(index, page)| {
                let item = div()
                    .id(("page", index))
                    .h(theme.quick_row_height)
                    .flex()
                    .items_center()
                    .gap(theme.spacing * 3.)
                    .px(theme.spacing * 3.)
                    .rounded(theme.radius_control)
                    .hover(move |style| style.bg(hover_bg))
                    .child(div().font_family(ui::ICON_FONT).child(page.glyph()))
                    .child(page.title(text))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.page = page;
                        this.shows += 1;
                        this.refused = None;
                        this.reset_armed = None;
                        // A page asks to be seen: the search lets go.
                        if !this.query.is_empty() {
                            this.search.update(cx, |input, cx| input.set_text("", cx));
                            this.query.clear();
                        }
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }));
                if page == self.page && self.query.is_empty() {
                    item.bg(theme.selected_bg)
                } else {
                    item
                }
            })
            .collect();

        div()
            .size_full()
            .flex()
            .font_family(theme.font.clone())
            .text_size(theme.heading_text_size)
            .text_color(theme.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => this.submit(window, cx),
                    "escape" if !this.query.is_empty() => {
                        this.search.update(cx, |input, cx| input.set_text("", cx));
                        this.query.clear();
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .w(theme.settings_nav_width)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing)
                    .p(theme.spacing * 2.)
                    .child(
                        div()
                            .h(theme.launcher_search_height)
                            .flex_none()
                            .mb(theme.spacing * 2.)
                            .child(self.search.clone()),
                    )
                    .children(navigation),
            )
            .child(
                div()
                    .id(("content", self.page as usize))
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(theme.spacing * 2.)
                    .p(theme.spacing * 4.)
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex_none()
                            .text_size(theme.clock_text_size * 0.75)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .children(content)
                    .with_animation(
                        ("page-open", self.shows as usize),
                        Animation::new(theme.motion_open).with_easing(ease_out_quint()),
                        |content, progress| content.opacity(progress),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_valid_values_are_saved() {
        assert_eq!(mistake(Field::WebAddress, "https://a.test/?q={}"), None);
        for wrong in ["https://a.test/", "ftp://a.test/{}", ""] {
            assert!(mistake(Field::WebAddress, wrong).is_some(), "{wrong}");
        }
    }
}
