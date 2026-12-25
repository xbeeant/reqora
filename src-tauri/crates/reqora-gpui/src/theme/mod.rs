//! Web design token mirror (`src/index.css` -> GPUI).
//! Values come verbatim from the CSS custom properties so native rendering
//! matches the Web workbench in both light and dark themes.

use gpui_kit::{Rgba, rgb};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
}

impl ThemeMode {
    pub fn from_mode_name(value: &str) -> Self {
        if value == "dark" { Self::Dark } else { Self::Light }
    }

    pub fn as_str(self) -> &'static str {
        match self { Self::Light => "light", Self::Dark => "dark" }
    }
}

pub struct Palette {
    pub brand: [Rgba; 9],
    pub surface: Rgba,
    pub surface_muted: Rgba,
    pub surface_sunken: Rgba,
    pub border: Rgba,
    pub ink: Rgba,
    pub ink_soft: Rgba,
    pub ink_faint: Rgba,
    pub hover: Rgba,
    pub code_bg: Rgba,
    pub code_ink: Rgba,
    pub json_key: Rgba,
    pub json_string: Rgba,
    pub json_number: Rgba,
    pub json_bool: Rgba,
    pub ok: Rgba,
    pub ok_soft: Rgba,
    pub warn: Rgba,
    pub warn_soft: Rgba,
    pub danger: Rgba,
    pub danger_soft: Rgba,
    pub scroll: Rgba,
}

fn c(r: u8, g: u8, b: u8) -> Rgba {
    rgb(r as u32 * 0x010101 + (g as u32) * 0x000100 + b as u32)
}

pub fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Light => Palette {
            brand: [
                c(235, 245, 255), c(214, 234, 255), c(173, 214, 255),
                c(122, 190, 255), c(66, 158, 255), c(0, 132, 255),
                c(0, 108, 230), c(0, 87, 197), c(0, 55, 130),
            ],
            surface: c(255, 255, 255),
            surface_muted: c(245, 247, 250),
            surface_sunken: c(238, 242, 249),
            border: c(224, 230, 240),
            ink: c(24, 32, 48),
            ink_soft: c(88, 100, 120),
            ink_faint: c(145, 156, 175),
            hover: c(240, 244, 251),
            code_bg: c(248, 250, 253),
            code_ink: c(30, 41, 59),
            json_key: c(79, 70, 229),
            json_string: c(4, 120, 87),
            json_number: c(124, 58, 237),
            json_bool: c(194, 98, 14),
            ok: c(5, 135, 90),
            ok_soft: c(233, 250, 242),
            warn: c(180, 108, 8),
            warn_soft: c(255, 249, 230),
            danger: c(205, 42, 48),
            danger_soft: c(254, 241, 241),
            scroll: c(199, 208, 222),
        },
        ThemeMode::Dark => Palette {
            brand: [
                c(18, 34, 56), c(24, 44, 78), c(32, 58, 108),
                c(46, 88, 148), c(82, 148, 235), c(112, 168, 250),
                c(140, 186, 252), c(170, 205, 254), c(198, 222, 255),
            ],
            surface: c(21, 27, 40),
            surface_muted: c(15, 20, 31),
            surface_sunken: c(28, 35, 51),
            border: c(40, 49, 68),
            ink: c(229, 236, 247),
            ink_soft: c(156, 168, 189),
            ink_faint: c(105, 118, 140),
            hover: c(31, 40, 58),
            code_bg: c(13, 18, 28),
            code_ink: c(214, 224, 240),
            json_key: c(165, 173, 252),
            json_string: c(110, 214, 170),
            json_number: c(192, 150, 250),
            json_bool: c(240, 176, 96),
            ok: c(74, 208, 152),
            ok_soft: c(18, 48, 40),
            warn: c(240, 182, 92),
            warn_soft: c(52, 41, 20),
            danger: c(248, 124, 124),
            danger_soft: c(56, 27, 30),
            scroll: c(62, 74, 96),
        },
    }
}

pub fn method_color(method: &str, mode: ThemeMode) -> Rgba {
    let p = palette(mode);
    match method.to_ascii_uppercase().as_str() {
        "GET" => p.ok,
        "POST" => p.json_bool,
        "PUT" => c(37, 99, 235),
        "PATCH" => p.json_number,
        "DELETE" => p.danger,
        "HEAD" | "OPTIONS" => p.ink_faint,
        "WS" | "WSS" | "TCP" | "MQTT" => c(124, 58, 237),
        _ => p.ink_soft,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_match_web_css_ramp() {
        let light = palette(ThemeMode::Light);
        let dark = palette(ThemeMode::Dark);
        assert_eq!(light.surface, c(255, 255, 255));
        assert_eq!(light.brand[5], c(0, 132, 255));
        assert_eq!(dark.surface, c(21, 27, 40));
        assert_eq!(dark.brand[5], c(112, 168, 250));
        assert_eq!(light.ink, c(24, 32, 48));
        assert_eq!(dark.ink, c(229, 236, 247));
        assert_eq!(ThemeMode::from_mode_name("dark"), ThemeMode::Dark);
        assert_eq!(ThemeMode::Light.as_str(), "light");
    }
}
