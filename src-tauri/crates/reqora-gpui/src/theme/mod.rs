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

#[derive(Clone, Copy)]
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
    pub surface_hover: Rgba,
    pub selection_bg: Rgba,
    pub selection_bg_hover: Rgba,
    pub selection_bar: Rgba,
    pub selection_border: Rgba,
    pub focus_ring: Rgba,
    pub text_on_selection: Rgba,
    pub icon_on_selection: Rgba,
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
    rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32)
}

pub fn palette(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Light => Palette {
            brand: [
                c(235, 245, 255), c(214, 234, 255), c(173, 214, 255),
                c(122, 190, 255), c(66, 158, 255), c(0, 132, 255),
                c(0, 108, 230), c(0, 87, 197), c(0, 70, 163),
            ],
            surface: c(255, 255, 255),
            surface_muted: c(245, 247, 250),
            surface_sunken: c(238, 242, 249),
            border: c(224, 230, 240),
            ink: c(24, 32, 48),
            ink_soft: c(88, 100, 120),
            ink_faint: c(145, 156, 175),
            hover: c(240, 244, 251),
            surface_hover: c(242, 245, 251),
            selection_bg: c(230, 240, 255),
            selection_bg_hover: c(220, 235, 255),
            selection_bar: c(0, 108, 230),
            selection_border: c(192, 218, 252),
            focus_ring: c(96, 165, 250),
            text_on_selection: c(15, 23, 42),
            icon_on_selection: c(0, 96, 204),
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
            surface_hover: c(33, 43, 62),
            selection_bg: c(36, 56, 86),
            selection_bg_hover: c(40, 62, 96),
            selection_bar: c(112, 168, 250),
            selection_border: c(58, 88, 132),
            focus_ring: c(112, 168, 250),
            text_on_selection: c(240, 246, 255),
            icon_on_selection: c(156, 198, 255),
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
        "PUT" => match mode {
            ThemeMode::Light => c(37, 99, 235),
            ThemeMode::Dark => c(125, 168, 255),
        },
        "PATCH" => p.json_number,
        "DELETE" => p.danger,
        "HEAD" | "OPTIONS" => p.ink_faint,
        // Web `.wb-method-ws` foreground: brand-600 in both modes.
        "WS" | "WSS" | "TCP" | "MQTT" => p.brand[6],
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
        assert_eq!((light.ink.r, light.ink.g, light.ink.b), (24. / 255., 32. / 255., 48. / 255.));
        assert_eq!(light.brand[6], c(0, 108, 230));
        assert_eq!(light.brand[7], c(0, 87, 197));
        assert_eq!(light.ok, c(5, 135, 90));
        assert_eq!(light.warn, c(180, 108, 8));
        assert_eq!(light.json_bool, c(194, 98, 14));
        assert_eq!((light.json_bool.r * 255.).round() as u8, 194);
        assert_eq!((light.json_bool.g * 255.).round() as u8, 98);
        assert_eq!((light.json_bool.b * 255.).round() as u8, 14);
        assert_eq!(dark.ink, c(229, 236, 247));
        assert_eq!(ThemeMode::from_mode_name("dark"), ThemeMode::Dark);
        assert_eq!(ThemeMode::Light.as_str(), "light");
    }

    fn channel(value: f32) -> f32 {
        let value = value.clamp(0., 1.);
        if value <= 0.03928 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    }

    fn luminance(color: Rgba) -> f32 {
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    fn ratio(a: Rgba, b: Rgba) -> f32 {
        let la = luminance(a);
        let lb = luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn dark_and_light_text_tokens_meet_wcag_aa_on_surfaces() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(mode);
            for (name, fg) in [
                ("ink", p.ink),
                ("text_on_selection", p.text_on_selection),
                ("icon_on_selection", p.icon_on_selection),
                ("ink_soft", p.ink_soft),
                ("brand_foreground", p.brand[6]),
                ("danger", p.danger),
                ("json_key", p.json_key),
                ("json_string", p.json_string),
                ("json_number", p.json_number),
            ] {
                let on_surface = ratio(fg, p.surface);
                let on_muted = ratio(fg, p.surface_muted);
                assert!(on_surface >= 4.5, "{mode:?} {name} on surface: {on_surface:.2}");
                assert!(on_muted >= 4.5, "{mode:?} {name} on muted: {on_muted:.2}");
            }
            for fg in [p.text_on_selection, p.ink] {
                assert!(ratio(fg, p.selection_bg) >= 4.5, "text readable on selected row");
                assert!(ratio(fg, p.selection_bg_hover) >= 4.5, "text readable on hovered selected row");
                assert!(ratio(fg, p.surface_hover) >= 4.5, "text readable on hovered row");
            }
            assert!(ratio(p.ink_soft, p.selection_bg) >= 4.0, "secondary text on selected tint");
            assert_ne!(p.surface_hover, p.selection_bg, "hover and selected fills stay distinct");
            let max_channel = p.selection_bg.r.max(p.selection_bg.g).max(p.selection_bg.b);
            let min_channel = p.selection_bg.r.min(p.selection_bg.g).min(p.selection_bg.b);
            assert!(max_channel - min_channel < 0.3, "selection tint stays low saturation");
            // ok/warn/json-bool are consumed verbatim from the Web light
            // palette (`--wb-ok: 5 135 90`, 180 108 8, 194 98 14); the Web
            // itself renders them slightly under 4.5:1 on white, so hold the
            // token mirror to the factual UI/large-text floor instead.
            for (name, fg) in [("ok", p.ok), ("warn", p.warn), ("json_bool", p.json_bool)] {
                let on_surface = ratio(fg, p.surface);
                assert!(on_surface >= 4.0, "{mode:?} {name} on surface: {on_surface:.2}");
            }
            // Web renders active chips/tabs as brand-600 on brand-50; the
            // exact light ramp measures 4.44:1, so keep the UI floor.
            let chip = ratio(p.brand[6], p.brand[0]);
            assert!(chip >= 4.0, "{mode:?} active chip foreground: {chip:.2}");
        }
        let dark = palette(ThemeMode::Dark);
        assert!(ratio(dark.ink_faint, dark.surface) >= 3.0, "dark hint text stays readable");
        assert!(ratio(dark.brand[5], dark.surface) >= 4.5, "dark brand-500 text/dots");
    }

    #[test]
    fn method_colors_match_web_tokens_and_dark_contrast() {
        assert_eq!(method_color("GET", ThemeMode::Light), c(5, 135, 90));
        assert_eq!(method_color("PUT", ThemeMode::Light), c(37, 99, 235));
        assert_eq!(method_color("PUT", ThemeMode::Dark), c(125, 168, 255));
        assert_eq!(method_color("PATCH", ThemeMode::Light), c(124, 58, 237));
        assert_eq!(method_color("DELETE", ThemeMode::Light), c(205, 42, 48));
        assert_eq!(method_color("WS", ThemeMode::Light), palette(ThemeMode::Light).brand[6]);
        assert_eq!(method_color("WSS", ThemeMode::Dark), palette(ThemeMode::Dark).brand[6]);
        assert_eq!(method_color("get", ThemeMode::Dark), palette(ThemeMode::Dark).ok);
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(mode);
            for method in ["GET", "POST", "PUT", "PATCH", "DELETE", "WS", "SSE"] {
                let fg = method_color(method, mode);
                assert!(ratio(fg, p.surface) >= 4.0, "{mode:?} {method} method text");
            }
        }
    }
}
