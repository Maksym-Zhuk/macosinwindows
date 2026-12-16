//! The tiles of the panel: how they look, what a click does, and editing them.

use config::{Tile, TileKind};
use gpui::{AnyElement, Context, IntoElement, Pixels, Render, SharedString, Window, div, px};

use super::*;
use crate::quick_settings::grid;

const GLYPH_MIC: &str = "\u{E720}";
const GLYPH_CAMERA: &str = "\u{E722}";
const GLYPH_DISPLAY: &str = "\u{E7F4}";
const GLYPH_BATTERY: &str = "\u{E83F}";
const GLYPH_EDIT: &str = "\u{E70F}";
const GLYPH_GEAR: &str = "\u{E713}";
const GLYPH_REMOVE: &str = "\u{E711}";
const GLYPH_RESIZE: &str = "\u{E740}";

const SCREENCLIP: &str = "ms-screenclip:";
const NIGHT_LIGHT_PAGE: &str = "ms-settings:nightlight";
const BATTERY_PAGE: &str = "ms-settings:batterysaver";
/// Time for the panel to fade before the screenshot tool starts.
const SCREENSHOT_WAIT: std::time::Duration = std::time::Duration::from_millis(350);

/// What a tile shows now.
struct Info {
    glyph: &'static str,
    title: SharedString,
    subtitle: SharedString,
    on: bool,
    /// Can be pressed.
    enabled: bool,
    page: Option<Page>,
}

/// A tile being dragged to another place in the panel.
struct DraggedTile(TileKind);

struct TileGhost(&'static str);

impl Render for TileGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<ui::Theme>();
        div()
            .size(theme.quick_tile_height)
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_button)
            .bg(theme.accent)
            .text_color(theme.on_accent)
            .font_family(ui::ICON_FONT)
            .text_size(theme.topbar_icon_size)
            .child(self.0)
    }
}

/// The name of a small tile, shown when the pointer rests on it.
struct TileTip(SharedString);

impl Render for TileTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<ui::Theme>();
        div()
            .px(theme.spacing * 2.)
            .py(theme.spacing)
            .rounded(theme.radius_control)
            .bg(theme.flyout_bg)
            .border_1()
            .border_color(theme.panel_border)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .child(self.0.clone())
    }
}

impl QuickView {
    fn info(&self, kind: TileKind, cx: &gpui::App) -> Info {
        let text = strings::get();
        let on_off = |on: bool| SharedString::from(if on { text.on } else { text.off });
        let link = |glyph, title: &'static str| Info {
            glyph,
            title: title.into(),
            subtitle: text.opens_windows.into(),
            on: false,
            enabled: true,
            page: None,
        };
        match kind {
            TileKind::Wifi => {
                let state = &self.wifi.read(cx).state;
                let on = state.radio == Some(true);
                let connected = state
                    .networks
                    .iter()
                    .find(|network| network.connected)
                    .map(|network| SharedString::from(network.name.clone()));
                Info {
                    glyph: GLYPH_WIFI,
                    title: text.wifi.into(),
                    subtitle: connected.unwrap_or_else(|| on_off(on)),
                    on,
                    enabled: state.radio.is_some(),
                    page: Some(Page::Wifi),
                }
            }
            TileKind::Bluetooth => {
                let on = self.bluetooth == Some(true);
                let connected = self
                    .devices
                    .iter()
                    .flatten()
                    .find(|device| device.connected)
                    .map(|device| SharedString::from(device.name.clone()));
                Info {
                    glyph: GLYPH_BLUETOOTH,
                    title: text.bluetooth.into(),
                    subtitle: connected.filter(|_| on).unwrap_or_else(|| on_off(on)),
                    on,
                    enabled: true,
                    page: Some(Page::Bluetooth),
                }
            }
            TileKind::Theme => {
                let (glyph, title) = if self.dark {
                    (GLYPH_MOON, text.dark_theme)
                } else {
                    (GLYPH_SUN, text.light_theme)
                };
                Info {
                    glyph,
                    title: title.into(),
                    subtitle: on_off(self.dark),
                    on: self.dark,
                    enabled: true,
                    page: None,
                }
            }
            TileKind::Microphone => {
                let muted = self.status.read(cx).status.microphone;
                let on = muted == Some(false);
                Info {
                    glyph: GLYPH_MIC,
                    title: text.microphone.into(),
                    subtitle: on_off(on),
                    on,
                    enabled: muted.is_some(),
                    page: None,
                }
            }
            TileKind::Screenshot => Info {
                glyph: GLYPH_CAMERA,
                title: text.screenshot.into(),
                subtitle: text.screenshot_hint.into(),
                on: false,
                enabled: true,
                page: None,
            },
            TileKind::Awake => {
                let on = platform::power::awake();
                Info {
                    glyph: GLYPH_EYE,
                    title: text.stay_awake.into(),
                    subtitle: on_off(on),
                    on,
                    enabled: true,
                    page: None,
                }
            }
            TileKind::Project => Info {
                glyph: GLYPH_DISPLAY,
                title: text.project.into(),
                subtitle: if platform::monitors::all().len() > 1 {
                    text.several_screens.into()
                } else {
                    text.one_screen.into()
                },
                on: false,
                enabled: true,
                page: Some(Page::Project),
            },
            TileKind::Quiet => link(GLYPH_QUIET, text.do_not_disturb),
            TileKind::NightLight => link(GLYPH_SUN, text.night_light),
            TileKind::BatterySaver => link(GLYPH_BATTERY, text.battery_saver),
        }
    }

    /// What a click on a tile does.
    fn press(&mut self, kind: TileKind, window: &mut Window, cx: &mut Context<Self>) {
        let open = |uri: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            open_page(uri, cx);
            crate::motion::leave(window, cx);
        };
        match kind {
            TileKind::Wifi => {
                if let Some(on) = self.wifi.read(cx).state.radio {
                    wifi::set_radio(!on);
                }
            }
            TileKind::Bluetooth => self.toggle_bluetooth(cx),
            TileKind::Theme => self.toggle_theme(cx),
            TileKind::Microphone => {
                if let Some(muted) = self.status.read(cx).status.microphone {
                    platform::status::set_mic_muted(!muted);
                }
            }
            TileKind::Screenshot => {
                crate::motion::leave(window, cx);
                cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(SCREENSHOT_WAIT).await;
                    cx.update(|cx| open_page(SCREENCLIP, cx));
                })
                .detach();
            }
            TileKind::Awake => {
                platform::power::keep_awake(!platform::power::awake());
                cx.notify();
            }
            TileKind::Project => self.go(Page::Project, cx),
            TileKind::Quiet => open(NOTIFICATIONS_PAGE, window, cx),
            TileKind::NightLight => open(NIGHT_LIGHT_PAGE, window, cx),
            TileKind::BatterySaver => open(BATTERY_PAGE, window, cx),
        }
    }

    /// Shows a page of the panel.
    pub(super) fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        self.shows += 1;
        self.asking = None;
        self._devices = None;
        match page {
            Page::Wifi => wifi::scan(),
            Page::Bluetooth => self.watch_devices(true, cx),
            Page::Main | Page::Project => {}
        }
        cx.notify();
    }

    /// Reads the paired Bluetooth devices, and again every few seconds while
    /// `keep` is set (a page is showing them).
    pub(super) fn watch_devices(&mut self, keep: bool, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            loop {
                let found = cx
                    .background_executor()
                    .spawn(async { platform::bluetooth::paired().ok() })
                    .await;
                let alive = this.update(cx, |this, cx| {
                    if found.is_some() && this.devices != found {
                        this.devices = found;
                        cx.notify();
                    }
                });
                if alive.is_err() || !keep {
                    break;
                }
                cx.background_executor().timer(DEVICES_POLL).await;
            }
        });
        if keep {
            self._devices = Some(task);
        } else {
            task.detach();
        }
    }

    fn column(theme: &ui::Theme) -> Pixels {
        let inner = theme.quick_width - theme.spacing * 6. - px(2.);
        (inner - theme.spacing * 2. * 3.) / grid::COLUMNS as f32
    }

    fn tile_width(tile: Tile, theme: &ui::Theme) -> Pixels {
        let column = Self::column(theme);
        if tile.wide {
            column * 2. + theme.spacing * 2.
        } else {
            column
        }
    }

    /// A tile as the panel shows it.
    fn tile_view(&self, tile: Tile, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let info = self.info(tile.kind, cx);
        let kind = tile.kind;
        let (background, hover, color, quiet) = if info.on {
            (
                theme.accent,
                theme.accent_hover,
                theme.on_accent,
                theme.on_accent.opacity(0.8),
            )
        } else {
            (
                theme.placeholder_bg,
                theme.hover_bg,
                theme.text,
                theme.text_secondary,
            )
        };
        let glyph = div()
            .font_family(ui::ICON_FONT)
            .text_size(theme.topbar_icon_size)
            .flex_none()
            .child(info.glyph);
        let base = div()
            .id(("tile", kind as usize))
            .w(Self::tile_width(tile, theme))
            .h(theme.quick_tile_height)
            .flex_none()
            .flex()
            .items_center()
            .rounded(theme.radius_button)
            .bg(background)
            .text_color(color)
            .hover(move |style| style.bg(hover))
            .opacity(if info.enabled { 1.0 } else { 0.5 })
            .on_click(cx.listener(move |this, _, window, cx| this.press(kind, window, cx)));
        if !tile.wide {
            let title = info.title.clone();
            let base = base.justify_center().child(glyph).tooltip(move |_, cx| {
                let title = title.clone();
                cx.new(|_| TileTip(title)).into()
            });
            return match info.page {
                Some(page) => base
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, _, _, cx| this.go(page, cx)),
                    )
                    .into_any_element(),
                None => base.into_any_element(),
            };
        }
        let arrow = info.page.map(|page| {
            self.icon_button(theme, ("more", kind as usize), GLYPH_FORWARD)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.go(page, cx);
                }))
        });
        base.gap(theme.spacing * 2.)
            .pl(theme.spacing * 3.)
            .pr(theme.spacing)
            .child(glyph)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(div().truncate().child(info.title))
                    .child(div().truncate().text_color(quiet).child(info.subtitle)),
            )
            .children(arrow)
            .into_any_element()
    }

    /// A tile while the set is being edited: it can be dragged, resized or
    /// taken away.
    fn edit_view(&self, tile: Tile, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let info = self.info(tile.kind, cx);
        let kind = tile.kind;
        let glyph = info.glyph;
        let corner = |id: &'static str, glyph: &'static str| {
            div()
                .id((id, kind as usize))
                .size(theme.spacing * 5.)
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radius_control)
                .bg(theme.flyout_bg)
                .font_family(ui::ICON_FONT)
                .text_size(theme.text_size)
                .child(glyph)
        };
        let remove = corner("remove", GLYPH_REMOVE)
            .absolute()
            .top(px(2.))
            .right(px(2.))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.edit(cx, |tiles| grid::remove(tiles, kind));
            }));
        let resize = corner("resize", GLYPH_RESIZE)
            .absolute()
            .bottom(px(2.))
            .right(px(2.))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.edit(cx, |tiles| grid::resize(tiles, kind));
            }));
        let mut view = div()
            .id(("edit", kind as usize))
            .relative()
            .w(Self::tile_width(tile, theme))
            .h(theme.quick_tile_height)
            .flex_none()
            .flex()
            .items_center()
            .gap(theme.spacing * 2.)
            .px(theme.spacing * 3.)
            .rounded(theme.radius_button)
            .bg(theme.placeholder_bg)
            .border_1()
            .border_color(theme.accent)
            .child(
                div()
                    .font_family(ui::ICON_FONT)
                    .text_size(theme.topbar_icon_size)
                    .flex_none()
                    .child(glyph),
            )
            .on_drag(DraggedTile(kind), move |_, _, _, cx| {
                cx.new(|_| TileGhost(glyph))
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedTile, _, cx| {
                let from = dragged.0;
                this.edit(cx, |tiles| grid::shift(tiles, from, kind));
            }))
            .child(remove)
            .child(resize);
        if tile.wide {
            view = view.child(div().flex_1().min_w(px(0.)).truncate().child(info.title));
        } else {
            view = view.justify_center();
        }
        view.into_any_element()
    }

    /// A tile that is not in the panel, to be put in.
    fn spare_view(&self, kind: TileKind, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let info = self.info(kind, cx);
        let title = info.title.clone();
        let hover_bg = theme.hover_bg;
        div()
            .id(("spare", kind as usize))
            .w(Self::column(theme))
            .h(theme.quick_tile_height)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .gap(theme.spacing)
            .rounded(theme.radius_button)
            .bg(theme.placeholder_bg)
            .hover(move |style| style.bg(hover_bg))
            .font_family(ui::ICON_FONT)
            .text_size(theme.topbar_icon_size)
            .child(info.glyph)
            .child(div().text_size(theme.text_size).child(ui::glyph::ADD))
            .tooltip(move |_, cx| {
                let title = title.clone();
                cx.new(|_| TileTip(title)).into()
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.edit(cx, |tiles| grid::add(tiles, kind));
            }))
            .into_any_element()
    }

    /// Changes the set of tiles and keeps it.
    fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Vec<Tile>)) {
        change(&mut self.tiles);
        self.save_tiles(cx);
        cx.notify();
    }

    fn save_tiles(&self, cx: &mut Context<Self>) {
        let tiles = self.tiles.clone();
        let resources = cx.global_mut::<crate::surfaces::Resources>();
        resources.config.quick_settings.tiles = tiles.clone();
        let path = resources.config_path.clone();
        cx.background_executor()
            .spawn(async move {
                let saved = config::update(&path, |config| config.quick_settings.tiles = tiles);
                if let Err(error) = saved {
                    tracing::warn!(%error, "cannot save the tiles");
                }
            })
            .detach();
    }

    pub(super) fn stop_editing(&mut self, cx: &mut Context<Self>) {
        self.editing = false;
        cx.notify();
    }

    fn rows_of(
        &self,
        tiles: &[Tile],
        theme: &ui::Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let editing = self.editing;
        grid::rows(tiles)
            .into_iter()
            .map(|row| {
                let tiles: Vec<AnyElement> = row
                    .into_iter()
                    .map(|tile| {
                        if editing {
                            self.edit_view(tile, theme, cx)
                        } else {
                            self.tile_view(tile, theme, cx)
                        }
                    })
                    .collect();
                div()
                    .flex()
                    .gap(theme.spacing * 2.)
                    .children(tiles)
                    .into_any_element()
            })
            .collect()
    }

    fn grid_view(&self, rows: Vec<AnyElement>, theme: &ui::Theme) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(theme.spacing * 2.)
            .children(rows)
            .into_any_element()
    }

    fn grid_height(rows: usize, theme: &ui::Theme) -> Pixels {
        theme.quick_tile_height * rows as f32 + theme.spacing * 2. * rows.saturating_sub(1) as f32
    }

    /// The tiles that are not in the panel, as small ones.
    fn spare(&self) -> Vec<Tile> {
        grid::missing(&self.tiles)
            .into_iter()
            .map(|kind| Tile { kind, wide: false })
            .collect()
    }

    fn toolbar(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let edit = self
            .icon_button(theme, "edit-tiles", GLYPH_EDIT)
            .tooltip(|_, cx| {
                let name = SharedString::from(strings::get().edit_tiles);
                cx.new(|_| TileTip(name)).into()
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.editing = true;
                cx.notify();
            }));
        let settings = self
            .icon_button(theme, "shell-settings", GLYPH_GEAR)
            .on_click(|_, window, cx| {
                crate::settings::open(cx);
                crate::motion::leave(window, cx);
            });
        div()
            .h(theme.quick_row_height)
            .flex()
            .items_center()
            .justify_end()
            .gap(theme.spacing * 2.)
            .child(edit)
            .child(settings)
            .into_any_element()
    }

    fn edit_bar(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex_1()
                .h(theme.quick_row_height)
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radius_control)
                .child(label)
        };
        let (hover_bg, accent_hover) = (theme.hover_bg, theme.accent_hover);
        let default = button("default-set", strings::get().default_set)
            .bg(theme.placeholder_bg)
            .hover(move |style| style.bg(hover_bg))
            .on_click(cx.listener(|this, _, _, cx| {
                this.edit(cx, |tiles| *tiles = config::QuickConfig::default().tiles);
            }));
        let done = button("tiles-done", strings::get().done)
            .bg(theme.accent)
            .text_color(theme.on_accent)
            .hover(move |style| style.bg(accent_hover))
            .on_click(cx.listener(|this, _, _, cx| this.stop_editing(cx)));
        div()
            .flex()
            .gap(theme.spacing * 2.)
            .child(default)
            .child(done)
            .into_any_element()
    }

    /// The heights of what the main page holds.
    pub(super) fn main_heights(&self, cx: &gpui::App) -> Vec<Pixels> {
        let theme = cx.global::<ui::Theme>();
        let row = theme.quick_row_height;
        let mut parts = Vec::new();
        let rows = grid::rows(&self.tiles).len();
        if rows > 0 {
            parts.push(Self::grid_height(rows, theme));
        }
        if self.editing {
            let spare = self.spare();
            if !spare.is_empty() {
                parts.push(row);
                parts.push(Self::grid_height(grid::rows(&spare).len(), theme));
            }
            parts.push(row);
            return parts;
        }
        if self.brightness.is_some() {
            parts.push(row);
        }
        if self.status.read(cx).status.volume.is_some() {
            parts.push(row);
            if self.outputs_open {
                let count = self.status.read(cx).status.outputs.len();
                parts.push(theme.menu_row_height * count as f32);
            }
        }
        if self.playing.is_some() {
            parts.push(theme.quick_art_size + theme.spacing * 4.);
        }
        parts.push(row);
        parts
    }

    pub(super) fn main_page(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut parts = Vec::new();
        let tiles = self.tiles.clone();
        if !tiles.is_empty() {
            let rows = self.rows_of(&tiles, theme, cx);
            parts.push(self.grid_view(rows, theme));
        }
        if self.editing {
            let spare = self.spare();
            if !spare.is_empty() {
                parts.push(
                    div()
                        .h(theme.quick_row_height)
                        .flex()
                        .items_center()
                        .text_color(theme.text_secondary)
                        .child(strings::get().can_add)
                        .into_any_element(),
                );
                let rows: Vec<AnyElement> = grid::rows(&spare)
                    .into_iter()
                    .map(|row| {
                        let items: Vec<AnyElement> = row
                            .into_iter()
                            .map(|tile| self.spare_view(tile.kind, theme, cx))
                            .collect();
                        div()
                            .flex()
                            .gap(theme.spacing * 2.)
                            .children(items)
                            .into_any_element()
                    })
                    .collect();
                parts.push(self.grid_view(rows, theme));
            }
            parts.push(self.edit_bar(theme, cx));
            return parts;
        }
        if let Some(slider) = &self.brightness {
            let percent = slider.read(cx).value();
            let icon = self.icon_button(theme, "brightness", GLYPH_SUN);
            parts.push(self.slider_row(
                theme,
                icon.into_any_element(),
                slider.clone(),
                percent,
                None,
            ));
        }
        if let Some(volume) = self.status.read(cx).status.volume {
            let mute = self
                .icon_button(
                    theme,
                    "mute",
                    ui::volume_glyph(volume.percent, volume.muted),
                )
                .on_click(move |_, _, _| platform::status::set_muted(!volume.muted));
            let more = self
                .icon_button(theme, "outputs", GLYPH_FORWARD)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.outputs_open = !this.outputs_open;
                    cx.notify();
                }));
            parts.push(self.slider_row(
                theme,
                mute.into_any_element(),
                self.volume.clone(),
                volume.percent,
                Some(more.into_any_element()),
            ));
            if self.outputs_open {
                parts.push(self.outputs(theme, cx));
            }
        }
        if let Some(playing) = &self.playing {
            parts.push(self.media_card(theme, playing, cx));
        }
        parts.push(self.toolbar(theme, cx));
        parts
    }
}
