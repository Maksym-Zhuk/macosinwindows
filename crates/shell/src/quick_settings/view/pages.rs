//! The pages of Bluetooth and of what the screens show.

use gpui::{AnyElement, Context, IntoElement, Pixels, SharedString, div, px};
use platform::power::Projection;

use super::*;

/// Devices shown before the list scrolls.
const DEVICE_ROWS: usize = 8;

impl QuickView {
    /// A row with a way back, a title and what the page offers on its right.
    fn page_header(
        &self,
        theme: &ui::Theme,
        title: &'static str,
        right: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let back = self
            .icon_button(theme, "back", GLYPH_BACK)
            .on_click(cx.listener(|this, _, _, cx| this.go(Page::Main, cx)));
        div()
            .h(theme.quick_row_height)
            .flex()
            .items_center()
            .gap(theme.spacing * 2.)
            .child(back)
            .child(
                div()
                    .flex_1()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(right)
            .into_any_element()
    }

    fn device_rows(&self) -> usize {
        self.devices
            .as_ref()
            .map_or(1, |devices| devices.len().clamp(1, DEVICE_ROWS))
    }

    /// The heights of the pages that are not the main one or Wi-Fi.
    pub(super) fn page_heights(&self, cx: &gpui::App) -> Vec<Pixels> {
        let row = cx.global::<ui::Theme>().quick_row_height;
        match self.page {
            Page::Bluetooth => vec![row, row * self.device_rows() as f32, row],
            Page::Project => vec![row, row * 4.],
            Page::Main | Page::Wifi => Vec::new(),
        }
    }

    pub(super) fn bluetooth_page(
        &self,
        theme: &ui::Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let on = self.bluetooth == Some(true);
        let switch = ui::toggle(theme, "bluetooth-radio", on)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_bluetooth(cx)))
            .into_any_element();
        let header = self.page_header(theme, strings::get().bluetooth, Some(switch), cx);

        let hover_bg = theme.hover_bg;
        let devices = self.devices.clone().unwrap_or_default();
        let list = if devices.is_empty() {
            div()
                .h(theme.quick_row_height)
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.text_secondary)
                .child(strings::get().no_devices)
                .into_any_element()
        } else {
            let rows: Vec<AnyElement> = devices
                .iter()
                .enumerate()
                .map(|(index, device)| {
                    div()
                        .id(("device", index))
                        .h(theme.quick_row_height)
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(theme.spacing * 2.)
                        .px(theme.spacing * 2.)
                        .rounded(theme.radius_control)
                        .hover(move |style| style.bg(hover_bg))
                        .child(
                            div()
                                .font_family(ui::ICON_FONT)
                                .text_size(theme.topbar_icon_size)
                                .flex_none()
                                .child(GLYPH_BLUETOOTH),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .child(SharedString::from(device.name.clone())),
                        )
                        .children(device.connected.then(|| {
                            div()
                                .flex_none()
                                .text_color(theme.text_secondary)
                                .child(strings::get().connected)
                        }))
                        .on_click(|_, window, cx| {
                            // Windows connects devices; the panel shows them.
                            open_page(BLUETOOTH_PAGE, cx);
                            crate::motion::leave(window, cx);
                        })
                        .into_any_element()
                })
                .collect();
            div()
                .id("devices-list")
                .h(theme.quick_row_height * self.device_rows() as f32)
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .children(rows)
                .into_any_element()
        };

        let add = div()
            .id("add-device")
            .h(theme.quick_row_height)
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius_control)
            .bg(theme.selected_bg)
            .hover(move |style| style.bg(hover_bg))
            .child(strings::get().add_device)
            .on_click(|_, window, cx| {
                open_page(BLUETOOTH_PAGE, cx);
                crate::motion::leave(window, cx);
            })
            .into_any_element();
        vec![header, list, add]
    }

    pub(super) fn project_page(
        &self,
        theme: &ui::Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let text = strings::get();
        let header = self.page_header(theme, text.project, None, cx);
        let hover_bg = theme.hover_bg;
        let options = [
            (text.proj_this, Projection::ThisScreen),
            (text.proj_duplicate, Projection::Duplicate),
            (text.proj_extend, Projection::Extend),
            (text.proj_second, Projection::SecondOnly),
        ];
        let mut parts = vec![header];
        parts.extend(
            options
                .into_iter()
                .enumerate()
                .map(|(index, (label, how))| {
                    div()
                        .id(("projection", index))
                        .h(theme.quick_row_height)
                        .flex()
                        .items_center()
                        .px(theme.spacing * 2.)
                        .rounded(theme.radius_control)
                        .hover(move |style| style.bg(hover_bg))
                        .child(label)
                        .on_click(move |_, window, cx| {
                            platform::power::project(how);
                            crate::motion::leave(window, cx);
                        })
                        .into_any_element()
                }),
        );
        parts
    }
}
