use std::time::Duration;

use gpui::{Global, Hsla, Pixels, SharedString, px, rgb, rgba};

/// Fluent design tokens (`SPEC.md` §3.1 and §12).
#[derive(Clone)]
pub struct Theme {
    /// Whether this is the dark set of colours.
    pub dark: bool,
    pub panel_bg: Hsla,
    pub panel_border: Hsla,
    pub hover_bg: Hsla,
    pub pressed_bg: Hsla,
    pub placeholder_bg: Hsla,
    pub separator: Hsla,
    pub indicator_running: Hsla,
    pub attention: Hsla,
    pub text: Hsla,
    pub accent: Hsla,
    /// The accent under the pointer.
    pub accent_hover: Hsla,

    pub radius_control: Pixels,
    pub radius_button: Pixels,
    pub radius_panel: Pixels,
    pub spacing: Pixels,

    pub indicator_running_width: Pixels,
    pub indicator_active_width: Pixels,
    pub indicator_height: Pixels,
    pub indicator_offset: Pixels,
    pub bounce_height: Pixels,
    pub bounce_duration: Duration,
    /// How long an icon that asks for attention stays up above a hidden dock.
    pub peek_hold: Duration,

    pub font: SharedString,
    pub text_size: Pixels,
    pub menu_width: Pixels,
    pub menu_row_height: Pixels,
    pub menu_separator_height: Pixels,
    pub menu_padding: Pixels,
    pub menu_gap: Pixels,
    /// Opacity of an icon that is about to be dragged off the dock.
    pub removing_opacity: f32,
    pub slide_duration: Duration,
    pub tooltip_delay: Duration,

    pub text_secondary: Hsla,
    pub field_bg: Hsla,
    pub selected_bg: Hsla,
    /// Tint over the blurred desktop behind the launcher.
    pub launcher_bg: Hsla,
    pub launcher_icon_size: Pixels,
    pub launcher_cell_width: Pixels,
    pub launcher_cell_height: Pixels,
    pub launcher_search_width: Pixels,
    pub launcher_search_height: Pixels,
    /// Room the dock takes below the launcher's list.
    pub launcher_dock_space: Pixels,
    /// The window previews over a dock icon: a card is a header and a picture.
    pub preview_card_width: Pixels,
    pub preview_thumb_height: Pixels,
    pub preview_header_height: Pixels,
    pub preview_gap: Pixels,
    /// Most windows shown in one go.
    pub preview_max_cards: usize,
    /// A folder of programs opened from the dock.
    pub folder_cell_width: Pixels,
    pub folder_cell_height: Pixels,
    pub folder_icon_size: Pixels,
    pub folder_title_height: Pixels,
    pub folder_columns: usize,
    /// How long an icon dragged over another must rest to make a folder.
    pub folder_hold: Duration,
    /// How long the pointer may be away from an icon and its previews before
    /// they close.
    pub preview_grace: Duration,
    pub search_text_size: Pixels,
    pub heading_text_size: Pixels,
    pub launcher_fade: Duration,
    /// How far the launcher's content rises while fading in.
    pub launcher_rise: Pixels,
    pub topbar_height: Pixels,
    /// Space between the bar's items and the screen edges.
    pub topbar_padding: Pixels,
    pub topbar_mark_size: Pixels,
    /// A clickable item of the bar.
    pub topbar_item_height: Pixels,
    pub topbar_item_padding: Pixels,
    pub topbar_icon_size: Pixels,
    /// The icons of background programs: a picture, its cell in the popup and
    /// how many cells stand in a row.
    pub tray_icon_size: Pixels,
    /// The window with the list of shortcuts.
    pub cheatsheet_width: Pixels,
    pub tray_cell: Pixels,
    pub tray_columns: usize,
    pub desktop_dot_size: Pixels,
    pub volume_popup_width: Pixels,
    pub volume_popup_height: Pixels,
    pub slider_track_height: Pixels,
    pub slider_thumb_size: Pixels,
    /// Tint over the blurred desktop behind the overview.
    pub overview_bg: Hsla,
    /// Space left and right of the windows and the desktops.
    pub overview_margin: Pixels,
    pub overview_gap: Pixels,
    /// Room below a window for its program's icon and name.
    pub overview_label_height: Pixels,
    pub overview_icon_size: Pixels,
    /// Where the desktop cards begin, and where the windows may.
    pub overview_strip_top: Pixels,
    pub overview_strip_height: Pixels,
    /// The same when there is only a heading, without desktops.
    pub overview_heading_height: Pixels,
    pub overview_card_width: Pixels,
    pub overview_highlight_width: Pixels,
    pub overview_duration: Duration,
    /// How far the windows fly past their places before settling.
    pub overview_overshoot: f32,
    /// Size and opacity of a window while it is dragged.
    pub overview_drag_scale: f32,
    pub overview_drag_opacity: f32,
    /// The pointer may move this far and still make a click.
    pub overview_drag_threshold: Pixels,
    /// How much bigger a desktop card is while it is carried, and the shadow
    /// under it.
    pub overview_lift_scale: f32,
    pub overview_lift_shadow: Hsla,
    pub overview_lift_shadow_blur: Pixels,
    /// Time for the cards of the strip to make room for each other.
    pub overview_glide_duration: Duration,

    /// Behind the desktops sliding past, and in the gap between them.
    pub switcher_bg: Hsla,
    /// Between two desktops sliding past.
    pub switcher_gap: Pixels,
    pub switcher_duration: Duration,
    /// How much of a swipe moves the screen when there is no desktop that way.
    pub switcher_resistance: f32,

    /// The panel of quick settings.
    pub quick_width: Pixels,
    pub quick_tile_height: Pixels,
    pub quick_row_height: Pixels,
    pub quick_art_size: Pixels,
    pub quick_network_rows: usize,

    /// The notification centre.
    pub notify_width: Pixels,
    pub notify_duration: Duration,
    pub calendar_cell_height: Pixels,
    pub clock_text_size: Pixels,
    /// Text on a fill of the accent colour.
    pub on_accent: Hsla,
    /// Background of the large panels: nearly solid, as what lies behind is
    /// not blurred enough to read over.
    pub flyout_bg: Hsla,

    /// The search field in the middle of the screen.
    pub switch_width: Pixels,
    pub switch_height: Pixels,
    /// The settings window.
    pub settings_width: Pixels,
    pub settings_height: Pixels,
    pub settings_nav_width: Pixels,
    pub settings_field_width: Pixels,

    pub search_width: Pixels,
    pub search_top: Pixels,
    pub search_field_height: Pixels,
    pub search_row_height: Pixels,
    pub search_heading_height: Pixels,
    /// The list scrolls beyond this height.
    pub search_max_list: Pixels,
    pub search_icon_size: Pixels,

    pub hint_width: Pixels,
    pub hint_height: Pixels,

    /// How long a menu, a panel or a note takes to come and to go, and how far
    /// it moves meanwhile.
    pub motion_open: Duration,
    pub motion_close: Duration,
    pub motion_offset: Pixels,
    /// False when animations are off: things take their place at once.
    pub animated: bool,
}

impl Global for Theme {}

impl Theme {
    /// `accent` is `0xRRGGBB`.
    pub fn new(dark: bool, accent: u32) -> Self {
        let pick = |on_dark: u32, on_light: u32| -> Hsla {
            rgba(if dark { on_dark } else { on_light }).into()
        };
        Self {
            dark,
            panel_bg: pick(0x20202099, 0xf3f3f3b3),
            panel_border: pick(0xffffff1f, 0x0000001a),
            hover_bg: pick(0xffffff17, 0x0000000f),
            pressed_bg: pick(0xffffff0d, 0x0000000a),
            placeholder_bg: pick(0xffffff14, 0x00000014),
            separator: pick(0xffffff26, 0x00000024),
            indicator_running: pick(0xffffff80, 0x00000073),
            attention: rgb(0xf7630c).into(),
            text: pick(0xffffffff, 0x1a1a1aff),
            accent: rgb(accent).into(),
            accent_hover: {
                let mut lighter: Hsla = rgb(accent).into();
                lighter.l = (lighter.l + 0.06).min(1.0);
                lighter
            },

            radius_control: px(4.),
            radius_button: px(8.),
            radius_panel: px(12.),
            spacing: px(4.),

            indicator_running_width: px(6.),
            indicator_active_width: px(16.),
            indicator_height: px(3.),
            indicator_offset: px(1.),
            bounce_height: px(6.),
            bounce_duration: Duration::from_millis(450),
            peek_hold: Duration::from_millis(1500),

            font: "Segoe UI Variable Text".into(),
            text_size: px(12.),
            menu_width: px(290.),
            menu_row_height: px(30.),
            menu_separator_height: px(9.),
            menu_padding: px(4.),
            menu_gap: px(8.),
            removing_opacity: 0.35,
            slide_duration: Duration::from_millis(150),
            tooltip_delay: Duration::from_millis(500),

            text_secondary: pick(0xffffff99, 0x0000008f),
            field_bg: pick(0x00000040, 0xffffffcc),
            selected_bg: pick(0xffffff24, 0x00000017),
            launcher_bg: pick(0x1a1a1ab3, 0xf3f3f3bf),
            launcher_icon_size: px(48.),
            launcher_cell_width: px(128.),
            launcher_cell_height: px(108.),
            launcher_search_width: px(480.),
            launcher_search_height: px(40.),
            launcher_dock_space: px(88.),
            preview_card_width: px(200.),
            preview_thumb_height: px(120.),
            preview_header_height: px(30.),
            preview_gap: px(8.),
            preview_max_cards: 8,
            folder_cell_width: px(92.),
            folder_cell_height: px(92.),
            folder_icon_size: px(44.),
            folder_title_height: px(44.),
            folder_columns: 4,
            folder_hold: Duration::from_millis(450),
            preview_grace: Duration::from_millis(250),
            search_text_size: px(15.),
            heading_text_size: px(14.),
            launcher_fade: Duration::from_millis(180),
            launcher_rise: px(12.),
            topbar_height: px(30.),
            topbar_padding: px(12.),
            topbar_mark_size: px(14.),
            topbar_item_height: px(22.),
            topbar_item_padding: px(6.),
            topbar_icon_size: px(14.),
            tray_icon_size: px(16.),
            cheatsheet_width: px(520.),
            tray_cell: px(36.),
            tray_columns: 6,
            desktop_dot_size: px(6.),
            volume_popup_width: px(280.),
            volume_popup_height: px(52.),
            slider_track_height: px(4.),
            slider_thumb_size: px(14.),
            overview_bg: pick(0x10101099, 0xe8e8e899),
            overview_margin: px(48.),
            overview_gap: px(24.),
            overview_label_height: px(32.),
            overview_icon_size: px(20.),
            overview_strip_top: px(24.),
            overview_strip_height: px(200.),
            overview_heading_height: px(72.),
            overview_card_width: px(180.),
            overview_highlight_width: px(3.),
            overview_duration: Duration::from_millis(250),
            overview_overshoot: 0.6,
            overview_drag_scale: 0.5,
            overview_drag_opacity: 0.8,
            overview_drag_threshold: px(6.),
            overview_lift_scale: 1.08,
            overview_lift_shadow: pick(0x00000080, 0x00000040),
            overview_lift_shadow_blur: px(24.),
            overview_glide_duration: Duration::from_millis(220),
            switcher_bg: pick(0x101010ff, 0x202020ff),
            switcher_gap: px(32.),
            switcher_duration: Duration::from_millis(280),
            switcher_resistance: 0.2,
            quick_width: px(340.),
            quick_tile_height: px(56.),
            quick_row_height: px(36.),
            quick_art_size: px(48.),
            quick_network_rows: 8,
            notify_width: px(360.),
            notify_duration: Duration::from_millis(220),
            calendar_cell_height: px(30.),
            clock_text_size: px(32.),
            on_accent: pick(0x000000ff, 0xffffffff),
            flyout_bg: pick(0x222222f7, 0xf3f3f3f7),
            switch_width: px(40.),
            switch_height: px(20.),
            settings_width: px(860.),
            settings_height: px(600.),
            settings_nav_width: px(200.),
            settings_field_width: px(300.),
            search_width: px(640.),
            search_top: px(170.),
            search_field_height: px(60.),
            search_row_height: px(38.),
            search_heading_height: px(28.),
            search_max_list: px(520.),
            search_icon_size: px(24.),
            hint_width: px(420.),
            hint_height: px(124.),
            motion_open: Duration::from_millis(180),
            motion_close: Duration::from_millis(120),
            motion_offset: px(8.),
            animated: true,
        }
    }
}

/// How much shows through the panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Density {
    Clear,
    Normal,
    Dense,
    Solid,
}

impl Density {
    fn apply(self, color: Hsla) -> Hsla {
        let a = match self {
            Density::Clear => color.a * 0.6,
            Density::Normal => color.a,
            Density::Dense => color.a + (1.0 - color.a) * 0.5,
            Density::Solid => 1.0,
        };
        Hsla { a, ..color }
    }
}

/// The shortest time an animation takes when animations are off.
const INSTANT: Duration = Duration::from_millis(1);

impl Theme {
    /// The panels more or less see-through than usual.
    pub fn with_density(mut self, density: Density) -> Self {
        for color in [
            &mut self.panel_bg,
            &mut self.flyout_bg,
            &mut self.launcher_bg,
            &mut self.overview_bg,
        ] {
            *color = density.apply(*color);
        }
        self
    }

    /// The programs of the launcher with icons of this size (logical pixels);
    /// the cells grow or shrink with them.
    pub fn with_launcher_icons(mut self, size: u32) -> Self {
        let size = px(size.clamp(24, 96) as f32);
        self.launcher_cell_height += size - self.launcher_icon_size;
        self.launcher_icon_size = size;
        self
    }

    /// Everything that moves by itself runs `factor` times as long, or with
    /// `None` takes its place at once. What follows the fingers is not affected.
    pub fn with_speed(mut self, factor: Option<f32>) -> Self {
        let Some(factor) = factor else {
            return self.without_motion();
        };
        if factor == 1.0 {
            return self;
        }
        for duration in self.durations() {
            *duration = duration.mul_f32(factor);
        }
        self
    }

    fn durations(&mut self) -> [&mut Duration; 9] {
        [
            &mut self.bounce_duration,
            &mut self.slide_duration,
            &mut self.launcher_fade,
            &mut self.overview_duration,
            &mut self.overview_glide_duration,
            &mut self.switcher_duration,
            &mut self.notify_duration,
            &mut self.motion_open,
            &mut self.motion_close,
        ]
    }

    fn without_motion(mut self) -> Self {
        for duration in self.durations() {
            *duration = INSTANT;
        }
        self.animated = false;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn density_changes_only_the_opacity_of_the_panels() {
        let theme = Theme::new(true, 0x0078D4);
        let alpha = |density: Density| theme.clone().with_density(density).panel_bg.a;
        assert!(alpha(Density::Clear) < alpha(Density::Normal));
        assert!(alpha(Density::Normal) < alpha(Density::Dense));
        assert_eq!(alpha(Density::Solid), 1.0);
        assert_eq!(alpha(Density::Normal), theme.panel_bg.a);
        let solid = theme.clone().with_density(Density::Solid);
        assert_eq!(
            (solid.panel_bg.h, solid.panel_bg.l),
            (theme.panel_bg.h, theme.panel_bg.l)
        );
        assert_eq!(solid.text, theme.text);
    }

    #[test]
    fn the_launcher_cell_follows_the_icon() {
        let theme = Theme::new(true, 0x0078D4);
        let (icon, cell) = (theme.launcher_icon_size, theme.launcher_cell_height);
        let big = theme.with_launcher_icons(64);
        assert_eq!(big.launcher_icon_size, px(64.));
        assert_eq!(big.launcher_cell_height - cell, px(64.) - icon);
    }

    #[test]
    fn without_motion_leaves_only_a_blink() {
        let theme = Theme::new(false, 0x0078D4).with_speed(None);
        assert_eq!(theme.overview_duration, INSTANT);
        assert_eq!(theme.slide_duration, INSTANT);
        assert_eq!(theme.motion_open, INSTANT);
        assert!(!theme.animated);
        // Waiting is not motion.
        assert!(theme.tooltip_delay > INSTANT);
    }

    #[test]
    fn the_speed_scales_every_duration() {
        let usual = Theme::new(true, 0x0078D4);
        let slow = usual.clone().with_speed(Some(2.0));
        assert_eq!(slow.motion_open, usual.motion_open * 2);
        assert_eq!(slow.overview_duration, usual.overview_duration * 2);
        assert!(slow.animated);
        assert_eq!(slow.tooltip_delay, usual.tooltip_delay);
        let same = usual.clone().with_speed(Some(1.0));
        assert_eq!(same.motion_close, usual.motion_close);
    }
}
