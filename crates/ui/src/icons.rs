//! Which glyph of the "Segoe Fluent Icons" font stands for a system state.
//! Pure logic.

/// The font the glyphs below belong to.
pub const ICON_FONT: &str = "Segoe Fluent Icons";

/// The speaker, with as many waves as the volume calls for.
pub fn volume_glyph(percent: u8, muted: bool) -> &'static str {
    match percent {
        _ if muted => "\u{E74F}",
        0 => "\u{E992}",
        1..=33 => "\u{E993}",
        34..=66 => "\u{E994}",
        _ => "\u{E995}",
    }
}

/// Wi-Fi with the signal strength, from 0 to 5 bars.
pub fn wifi_glyph(bars: u8) -> &'static str {
    match bars {
        0 | 1 => "\u{E872}",
        2 => "\u{E873}",
        3 => "\u{E874}",
        _ => "\u{E701}",
    }
}

pub const ETHERNET_GLYPH: &str = "\u{E839}";
pub const OFFLINE_GLYPH: &str = "\u{F384}";

/// The battery, filled in steps of ten percent.
pub fn battery_glyph(percent: u8, charging: bool) -> &'static str {
    const LEVELS: [&str; 11] = [
        "\u{E850}", "\u{E851}", "\u{E852}", "\u{E853}", "\u{E854}", "\u{E855}", "\u{E856}",
        "\u{E857}", "\u{E858}", "\u{E859}", "\u{E83F}",
    ];
    const CHARGING: [&str; 11] = [
        "\u{E85A}", "\u{E85B}", "\u{E85C}", "\u{E85D}", "\u{E85E}", "\u{E85F}", "\u{E860}",
        "\u{E861}", "\u{E862}", "\u{E83E}", "\u{EA93}",
    ];
    let level = usize::from(percent.min(100) / 10);
    if charging {
        CHARGING[level]
    } else {
        LEVELS[level]
    }
}

/// Glyphs of the menu items, by what the item does.
pub mod glyph {
    pub const INFO: &str = "\u{E946}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const SLIDERS: &str = "\u{E9E9}";
    pub const TASKS: &str = "\u{E9D9}";
    pub const SLEEP: &str = "\u{E708}";
    pub const LOCK: &str = "\u{E72E}";
    pub const RESTART: &str = "\u{E72C}";
    pub const POWER: &str = "\u{E7E8}";
    pub const PERSON: &str = "\u{E77B}";
    pub const CANCEL: &str = "\u{E711}";
    pub const ADD: &str = "\u{E710}";
    pub const OPEN: &str = "\u{E8A7}";
    pub const WINDOWS: &str = "\u{E7C4}";
    pub const PIN: &str = "\u{E718}";
    pub const UNPIN: &str = "\u{E77A}";
    pub const FOLDER: &str = "\u{E838}";
    pub const SWITCH: &str = "\u{E8AB}";
    pub const DELETE: &str = "\u{E74D}";
    pub const MINIMIZE: &str = "\u{E921}";
    pub const SHIELD: &str = "\u{EA18}";
    pub const CHECK: &str = "\u{E73E}";
    pub const VIEW: &str = "\u{E7B3}";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speaker_follows_the_volume() {
        assert_eq!(volume_glyph(80, true), volume_glyph(0, true));
        assert_ne!(volume_glyph(0, false), volume_glyph(1, false));
        assert_ne!(volume_glyph(33, false), volume_glyph(34, false));
        assert_ne!(volume_glyph(66, false), volume_glyph(67, false));
    }

    #[test]
    fn the_battery_fills_in_tens() {
        assert_eq!(battery_glyph(0, false), battery_glyph(9, false));
        assert_ne!(battery_glyph(9, false), battery_glyph(10, false));
        assert_eq!(battery_glyph(100, false), "\u{E83F}");
        assert_eq!(battery_glyph(200, true), "\u{EA93}");
        assert_ne!(battery_glyph(50, true), battery_glyph(50, false));
    }

    #[test]
    fn more_bars_mean_a_stronger_signal() {
        assert_eq!(wifi_glyph(0), wifi_glyph(1));
        assert_ne!(wifi_glyph(2), wifi_glyph(3));
        assert_eq!(wifi_glyph(4), wifi_glyph(5));
    }
}
