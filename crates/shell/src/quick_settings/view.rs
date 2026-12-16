use std::sync::Arc;
use std::time::Duration;

use config::AppTarget;
use gpui::{
    Animation, AnimationExt as _, AnyElement, AppContext as _, Context, Entity, FocusHandle,
    Focusable as _, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels,
    Render, RenderImage, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
    div, ease_out_quint, img, px,
};
use platform::media::{self, Control, Playing};
use platform::status::Volume;
use platform::wifi::{self, Failure, Network, Security};
use platform::window_style::SurfaceHandle;
use ui::{Slider, TextInput};

use super::WifiModel;
use crate::popup;
use crate::strings;
use crate::topbar::status::SystemStatus;
use crate::topbar::volume::change_volume;

/// How often the panel asks what is playing.
const MEDIA_POLL: Duration = Duration::from_secs(1);
/// How often the paired devices are read while their page is open.
const DEVICES_POLL: Duration = Duration::from_secs(3);

const BLUETOOTH_PAGE: &str = "ms-settings:bluetooth";
const NOTIFICATIONS_PAGE: &str = "ms-settings:notifications";
const NETWORK_LIST: &str = "ms-availablenetworks:";

const GLYPH_WIFI: &str = "\u{E701}";
const GLYPH_BLUETOOTH: &str = "\u{E702}";
const GLYPH_QUIET: &str = "\u{E7ED}";
const GLYPH_MOON: &str = "\u{E708}";
const GLYPH_SUN: &str = "\u{E706}";
const GLYPH_CHECK: &str = "\u{E73E}";
const GLYPH_BACK: &str = "\u{E72B}";
const GLYPH_FORWARD: &str = "\u{E76C}";
const GLYPH_REFRESH: &str = "\u{E72C}";
const GLYPH_LOCK: &str = "\u{E72E}";
const GLYPH_EYE: &str = "\u{E7B3}";
const GLYPH_PREVIOUS: &str = "\u{E892}";
const GLYPH_PLAY: &str = "\u{E768}";
const GLYPH_PAUSE: &str = "\u{E769}";
const GLYPH_NEXT: &str = "\u{E893}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Wifi,
    Bluetooth,
    Project,
}

mod pages;
mod tiles;

/// The cover of what is playing.
struct Art {
    bytes: Vec<u8>,
    image: Option<Arc<RenderImage>>,
}

pub struct QuickView {
    status: Entity<SystemStatus>,
    wifi: Entity<WifiModel>,
    page: Page,
    /// Counts page changes, so that each page fades in.
    shows: u64,
    volume: Entity<Slider>,
    brightness: Option<Entity<Slider>>,
    /// The brightness still to be written; `None` when nothing is waiting.
    wanted: Option<u8>,
    writing: bool,
    bluetooth: Option<bool>,
    /// The tiles of the panel, in order.
    tiles: Vec<config::Tile>,
    editing: bool,
    /// The paired Bluetooth devices, once read.
    devices: Option<Vec<platform::bluetooth::Device>>,
    dark: bool,
    playing: Option<Playing>,
    art: Option<Art>,
    outputs_open: bool,
    /// The network a password is being typed for.
    asking: Option<Network>,
    password: Entity<TextInput>,
    show_password: bool,
    focus: FocusHandle,
    height: Pixels,
    surface: Option<SurfaceHandle>,
    _media: Task<()>,
    _devices: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

fn open_page(uri: &'static str, cx: &gpui::App) {
    cx.background_executor()
        .spawn(async move {
            let target = AppTarget::Uri { uri: uri.into() };
            if let Err(error) = platform::launch::launch(&target) {
                tracing::warn!(%error, uri, "cannot open the settings page");
            }
        })
        .detach();
}

fn decode(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let mut picture = image::load_from_memory(bytes).ok()?.to_rgba8();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))
}

impl QuickView {
    pub fn new(
        status: Entity<SystemStatus>,
        wifi: Entity<WifiModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let percent = status.read(cx).status.volume.map_or(0, |v| v.percent);
        let volume = cx.new(|_| Slider::new(percent));
        let password = cx.new(|cx| TextInput::new(strings::get().password, cx));
        password.update(cx, |input, cx| input.set_masked(true, cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);

        let moved = cx.subscribe(&volume, |this, _, event: &ui::Moved, cx| {
            change_volume(event.0, this.volume_now(cx).muted);
        });
        let changed = cx.observe(&status, |this, status, cx| {
            let percent = status.read(cx).status.volume.map_or(0, |v| v.percent);
            this.volume.update(cx, |slider, cx| slider.set(percent, cx));
            cx.notify();
        });
        let networks = cx.observe(&wifi, |_, _, cx| cx.notify());
        let left =
            popup::on_deactivate(window, cx, |_, window, cx| crate::motion::leave(window, cx));

        let media = cx.spawn(async move |this, cx| {
            loop {
                let found = cx
                    .background_executor()
                    .spawn(async { media::playing() })
                    .await;
                if this
                    .update(cx, |this, cx| this.show_playing(found, cx))
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(MEDIA_POLL).await;
            }
        });

        let mut this = Self {
            status,
            wifi,
            page: Page::Main,
            shows: 0,
            volume,
            brightness: None,
            wanted: None,
            writing: false,
            bluetooth: None,
            tiles: cx
                .global::<crate::surfaces::Resources>()
                .config
                .quick_settings
                .unique(),
            editing: false,
            devices: None,
            dark: platform::theme::system_theme().dark,
            playing: None,
            art: None,
            outputs_open: false,
            asking: None,
            password,
            show_password: false,
            focus,
            height: px(0.),
            surface: SurfaceHandle::of(window).ok(),
            _media: media,
            _devices: None,
            _subscriptions: vec![moved, changed, networks, left],
        };
        this.load(cx);
        this.watch_devices(false, cx);
        if super::START_ON_BLUETOOTH.swap(false, std::sync::atomic::Ordering::SeqCst) {
            this.go(Page::Bluetooth, cx);
        }
        this
    }

    /// Reads what is not watched: brightness and Bluetooth.
    fn load(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let (brightness, bluetooth) = cx
                .background_executor()
                .spawn(async { (platform::brightness::get(), platform::radios::bluetooth()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.bluetooth = bluetooth;
                this.brightness = brightness.map(|percent| {
                    let slider = cx.new(|_| Slider::new(percent));
                    let moved = cx.subscribe(&slider, |this, _, event: &ui::Moved, cx| {
                        this.set_brightness(event.0, cx);
                    });
                    this._subscriptions.push(moved);
                    slider
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// Writes one value at a time; only the latest of those waiting.
    fn set_brightness(&mut self, percent: u8, cx: &mut Context<Self>) {
        self.wanted = Some(percent);
        if self.writing {
            return;
        }
        self.writing = true;
        cx.spawn(async move |this, cx| {
            while let Ok(Some(percent)) = this.update(cx, |this, _| this.wanted.take()) {
                cx.background_executor()
                    .spawn(async move {
                        if let Err(error) = platform::brightness::set(percent) {
                            tracing::warn!(%error, "cannot set the brightness");
                        }
                    })
                    .await;
            }
            let _ = this.update(cx, |this, _| this.writing = false);
        })
        .detach();
    }

    fn show_playing(&mut self, found: Option<Playing>, cx: &mut Context<Self>) {
        let bytes = found.as_ref().and_then(|playing| playing.art.as_ref());
        if bytes != self.art.as_ref().map(|art| &art.bytes) {
            self.art = bytes.map(|bytes| Art {
                image: decode(bytes),
                bytes: bytes.clone(),
            });
        }
        if found != self.playing {
            self.playing = found;
            cx.notify();
        }
    }

    fn volume_now(&self, cx: &gpui::App) -> Volume {
        self.status.read(cx).status.volume.unwrap_or(Volume {
            percent: 0,
            muted: false,
        })
    }

    fn toggle_bluetooth(&mut self, cx: &mut Context<Self>) {
        let Some(on) = self.bluetooth else {
            open_page(BLUETOOTH_PAGE, cx);
            return;
        };
        cx.spawn(async move |this, cx| {
            let (allowed, now) = cx
                .background_executor()
                .spawn(async move {
                    let allowed = platform::radios::set_bluetooth(!on)
                        .inspect_err(|error| tracing::warn!(%error, "cannot switch Bluetooth"))
                        .unwrap_or(false);
                    (allowed, platform::radios::bluetooth())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.bluetooth = now;
                if !allowed {
                    open_page(BLUETOOTH_PAGE, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let dark = self.dark;
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = platform::theme::set_dark(dark) {
                    tracing::warn!(%error, "cannot change the theme");
                }
            })
            .detach();
        cx.notify();
    }

    fn pick(&mut self, network: Network, window: &mut Window, cx: &mut Context<Self>) {
        if network.connected {
            return;
        }
        match network.security {
            Security::Personal(_) if !network.saved => {
                self.asking = Some(network);
                self.show_password = false;
                self.password.update(cx, |input, cx| {
                    input.clear(cx);
                    input.set_masked(true, cx);
                });
                window.focus(&self.password.focus_handle(cx), cx);
            }
            Security::Other if !network.saved => open_page(NETWORK_LIST, cx),
            _ => {
                self.asking = None;
                wifi::connect(network, None);
            }
        }
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(network) = self.asking.clone() else {
            return;
        };
        let password = self.password.read(cx).text().to_owned();
        if password.is_empty() {
            return;
        }
        wifi::connect(network, Some(password));
        self.password.update(cx, |input, cx| input.clear(cx));
        self.asking = None;
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => {
                if self.asking.take().is_some() {
                    window.focus(&self.focus, cx);
                    cx.notify();
                } else if self.editing {
                    self.stop_editing(cx);
                } else if self.page != Page::Main {
                    self.go(Page::Main, cx);
                } else {
                    crate::motion::leave(window, cx);
                }
            }
            "enter" => self.submit(cx),
            _ => {}
        }
    }

    fn network_rows(&self, theme: &ui::Theme, cx: &gpui::App) -> usize {
        self.wifi
            .read(cx)
            .state
            .networks
            .len()
            .clamp(1, theme.quick_network_rows)
    }

    /// The height the current page needs.
    fn content_height(&self, cx: &gpui::App) -> Pixels {
        let theme = cx.global::<ui::Theme>();
        let gap = theme.spacing * 2.;
        let row = theme.quick_row_height;
        let padding = theme.spacing * 3.;
        let mut parts: Vec<Pixels> = Vec::new();
        match self.page {
            Page::Main => parts = self.main_heights(cx),
            Page::Bluetooth | Page::Project => parts = self.page_heights(cx),
            Page::Wifi => {
                let state = &self.wifi.read(cx).state;
                parts.push(row);
                parts.push(row * self.network_rows(theme, cx) as f32);
                if self.asking.is_some() {
                    parts.push(row + gap + row);
                }
                if state.connecting.is_some() || state.failure.is_some() {
                    parts.push(row);
                }
                if state.denied {
                    parts.push(row);
                    parts.push(row);
                }
            }
        }
        let total: Pixels = parts.iter().fold(px(0.), |sum, part| sum + *part);
        total + gap * parts.len().saturating_sub(1) as f32 + padding * 2. + px(2.)
    }

    fn icon_button(
        &self,
        theme: &ui::Theme,
        id: impl Into<gpui::ElementId>,
        glyph: &'static str,
    ) -> gpui::Stateful<gpui::Div> {
        let hover_bg = theme.hover_bg;
        div()
            .id(id)
            .size(theme.menu_row_height)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_control)
            .hover(move |style| style.bg(hover_bg))
            .font_family(ui::ICON_FONT)
            .text_size(theme.topbar_icon_size)
            .child(glyph)
    }

    fn slider_row(
        &self,
        theme: &ui::Theme,
        left: AnyElement,
        slider: Entity<Slider>,
        percent: u8,
        right: Option<AnyElement>,
    ) -> AnyElement {
        div()
            .h(theme.quick_row_height)
            .flex()
            .items_center()
            .gap(theme.spacing * 2.)
            .child(left)
            .child(div().flex_1().child(slider))
            .child(
                div()
                    .w(theme.spacing * 8.)
                    .flex_none()
                    .child(percent.to_string()),
            )
            .children(right)
            .into_any_element()
    }

    fn outputs(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let status = &self.status.read(cx).status;
        let hover_bg = theme.hover_bg;
        let rows: Vec<AnyElement> = status
            .outputs
            .iter()
            .enumerate()
            .map(|(index, output)| {
                let chosen = status.output.as_ref() == Some(&output.id);
                let id = output.id.clone();
                div()
                    .id(("output", index))
                    .h(theme.menu_row_height)
                    .flex()
                    .items_center()
                    .px(theme.spacing * 2.)
                    .gap(theme.spacing * 2.)
                    .rounded(theme.radius_control)
                    .hover(move |style| style.bg(hover_bg))
                    .child(
                        div()
                            .w(theme.spacing * 5.)
                            .flex_none()
                            .font_family(ui::ICON_FONT)
                            .children(chosen.then_some(GLYPH_CHECK)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .child(output.name.clone()),
                    )
                    .on_click(move |_, _, _| platform::status::set_output(id.clone()))
                    .into_any_element()
            })
            .collect();
        div().flex().flex_col().children(rows).into_any_element()
    }

    fn media_card(
        &self,
        theme: &ui::Theme,
        playing: &Playing,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art = self.art.as_ref().and_then(|art| art.image.clone());
        let picture = match art {
            Some(image) => img(image)
                .size(theme.quick_art_size)
                .rounded(theme.radius_control)
                .into_any_element(),
            None => div()
                .size(theme.quick_art_size)
                .rounded(theme.radius_control)
                .bg(theme.placeholder_bg)
                .into_any_element(),
        };
        let control = |id: &'static str, glyph, control: Control, cx: &mut Context<Self>| {
            self.icon_button(theme, id, glyph)
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.background_executor()
                        .spawn(async move { media::control(control) })
                        .detach();
                }))
        };
        let play = if playing.playing {
            GLYPH_PAUSE
        } else {
            GLYPH_PLAY
        };

        div()
            .h(theme.quick_art_size + theme.spacing * 4.)
            .flex()
            .items_center()
            .gap(theme.spacing * 2.)
            .px(theme.spacing * 2.)
            .rounded(theme.radius_button)
            .bg(theme.placeholder_bg)
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(div().truncate().child(playing.title.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_color(theme.text_secondary)
                            .child(playing.artist.clone()),
                    ),
            )
            .child(control("previous", GLYPH_PREVIOUS, Control::Previous, cx))
            .child(control("play", play, Control::PlayPause, cx))
            .child(control("next", GLYPH_NEXT, Control::Next, cx))
            .into_any_element()
    }

    fn network_row(
        &self,
        theme: &ui::Theme,
        index: usize,
        network: &Network,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover_bg = theme.hover_bg;
        let status = if network.connected {
            Some(strings::get().connected)
        } else if network.saved {
            Some(strings::get().saved_network)
        } else {
            None
        };
        let secured = network.security != Security::Open;
        let picked = network.clone();
        let asked = self
            .asking
            .as_ref()
            .is_some_and(|asked| asked.ssid == network.ssid);

        div()
            .id(("network", index))
            .h(theme.quick_row_height)
            .flex_none()
            .flex()
            .items_center()
            .gap(theme.spacing * 2.)
            .px(theme.spacing * 2.)
            .rounded(theme.radius_control)
            .hover(move |style| style.bg(hover_bg))
            .bg(if asked {
                theme.selected_bg
            } else {
                gpui::transparent_black()
            })
            .child(
                div()
                    .font_family(ui::ICON_FONT)
                    .text_size(theme.topbar_icon_size)
                    .flex_none()
                    .child(ui::wifi_glyph(network.bars)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .truncate()
                    .child(network.name.clone()),
            )
            .children(status.map(|status| {
                div()
                    .flex_none()
                    .text_color(theme.text_secondary)
                    .child(status)
            }))
            .children(secured.then(|| {
                div()
                    .font_family(ui::ICON_FONT)
                    .flex_none()
                    .child(GLYPH_LOCK)
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick(picked.clone(), window, cx);
            }))
            .into_any_element()
    }

    fn password_block(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> AnyElement {
        let gap = theme.spacing * 2.;
        let eye = self
            .icon_button(theme, "show-password", GLYPH_EYE)
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_password = !this.show_password;
                let masked = !this.show_password;
                this.password
                    .update(cx, |input, cx| input.set_masked(masked, cx));
            }));
        let hover_bg = theme.hover_bg;
        let connect = div()
            .id("connect")
            .h(theme.quick_row_height)
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_control)
            .bg(theme.selected_bg)
            .hover(move |style| style.bg(hover_bg))
            .child(strings::get().connect)
            .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .child(
                div()
                    .h(theme.quick_row_height)
                    .flex()
                    .items_center()
                    .gap(gap)
                    .child(div().flex_1().h_full().child(self.password.clone()))
                    .child(eye),
            )
            .child(connect)
            .into_any_element()
    }

    fn wifi_page(&self, theme: &ui::Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let state = self.wifi.read(cx).state.clone();
        let back = self
            .icon_button(theme, "back", GLYPH_BACK)
            .on_click(cx.listener(|this, _, _, cx| this.go(Page::Main, cx)));
        let refresh = self
            .icon_button(theme, "refresh", GLYPH_REFRESH)
            .on_click(|_, _, _| wifi::scan());
        let header = div()
            .h(theme.quick_row_height)
            .flex()
            .items_center()
            .gap(theme.spacing * 2.)
            .child(back)
            .child(
                div()
                    .flex_1()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(strings::get().wifi),
            )
            .child(refresh)
            .into_any_element();

        let rows = self.network_rows(theme, cx);
        let list = if state.radio != Some(true) || state.networks.is_empty() {
            let message = if state.radio != Some(true) {
                strings::get().wifi_off
            } else {
                strings::get().no_networks
            };
            div()
                .h(theme.quick_row_height * rows as f32)
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.text_secondary)
                .child(message)
                .into_any_element()
        } else {
            let networks: Vec<AnyElement> = state
                .networks
                .iter()
                .enumerate()
                .map(|(index, network)| self.network_row(theme, index, network, cx))
                .collect();
            div()
                .id("networks-list")
                .h(theme.quick_row_height * rows as f32)
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .children(networks)
                .into_any_element()
        };

        let mut parts = vec![header, list];
        if self.asking.is_some() {
            parts.push(self.password_block(theme, cx));
        }
        let message = if state.connecting.is_some() {
            Some(strings::get().connecting)
        } else {
            state.failure.as_ref().map(|(_, failure)| match failure {
                Failure::PasswordFormat => strings::get().bad_password,
                Failure::Refused => strings::get().refused,
            })
        };
        if let Some(message) = message {
            parts.push(
                div()
                    .h(theme.quick_row_height)
                    .flex()
                    .items_center()
                    .text_color(theme.text_secondary)
                    .child(message)
                    .into_any_element(),
            );
        }
        if state.denied {
            let hover_bg = theme.hover_bg;
            parts.push(
                div()
                    .h(theme.quick_row_height)
                    .flex()
                    .items_center()
                    .text_color(theme.text_secondary)
                    .child(strings::get().networks_denied)
                    .into_any_element(),
            );
            parts.push(
                div()
                    .id("windows-networks")
                    .h(theme.quick_row_height)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius_control)
                    .bg(theme.selected_bg)
                    .hover(move |style| style.bg(hover_bg))
                    .child(strings::get().windows_networks)
                    .on_click(|_, window, cx| {
                        open_page(NETWORK_LIST, cx);
                        crate::motion::leave(window, cx);
                    })
                    .into_any_element(),
            );
        }
        parts
    }
}

impl Render for QuickView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::pointer::forget_if_left(window, cx);
        let height = self.content_height(cx);
        if height != self.height {
            self.height = height;
            let width = cx.global::<ui::Theme>().quick_width;
            if let Some(surface) = self.surface {
                // Window messages must not be sent from inside an update.
                cx.foreground_executor()
                    .spawn(async move { surface.resize(width.into(), height.into()) })
                    .detach();
            }
        }
        let theme = cx.global::<ui::Theme>().clone();
        let parts = match self.page {
            Page::Main => self.main_page(&theme, cx),
            Page::Wifi => self.wifi_page(&theme, cx),
            Page::Bluetooth => self.bluetooth_page(&theme, cx),
            Page::Project => self.project_page(&theme, cx),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(theme.spacing * 2.)
            .p(theme.spacing * 3.)
            .bg(theme.flyout_bg)
            .border_1()
            .border_color(theme.panel_border)
            .rounded(theme.radius_panel)
            .font_family(theme.font.clone())
            .text_size(theme.text_size)
            .text_color(theme.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(theme.spacing * 2.)
                    .children(parts)
                    .with_animation(
                        ("page-open", self.shows as usize),
                        Animation::new(theme.motion_open).with_easing(ease_out_quint()),
                        |content, progress| content.opacity(progress),
                    ),
            )
    }
}
