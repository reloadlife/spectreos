//! Material You / Android 13 SpectreOS color palette and text helpers for Phone.

use bhoo::{Color, TextStyle};

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub background: Color,
    pub surface: Color,
    pub surface_high: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub primary: Color,
    pub on_primary: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
    pub outline: Color,
    pub divider: Color,
    pub call_green: Color,
    pub on_call_green: Color,
    pub end_red: Color,
    pub on_end_red: Color,
    pub sip_badge: Color,
    pub sip_badge_bg: Color,
    pub warning: Color,
    pub warning_bg: Color,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            dark: true,
            background: Color(16, 19, 24, 255),
            surface: Color(26, 30, 38, 255),
            surface_high: Color(36, 42, 54, 255),
            on_surface: Color(236, 240, 248, 255),
            on_surface_variant: Color(156, 166, 186, 255),
            primary: Color(158, 190, 255, 255),
            on_primary: Color(16, 30, 58, 255),
            primary_container: Color(36, 54, 92, 255),
            on_primary_container: Color(220, 232, 255, 255),
            outline: Color(68, 78, 96, 255),
            divider: Color(44, 50, 64, 255),
            call_green: Color(46, 184, 98, 255),
            on_call_green: Color(255, 255, 255, 255),
            end_red: Color(224, 68, 68, 255),
            on_end_red: Color(255, 255, 255, 255),
            sip_badge: Color(122, 214, 154, 255),
            sip_badge_bg: Color(26, 56, 40, 255),
            warning: Color(248, 198, 108, 255),
            warning_bg: Color(64, 48, 20, 255),
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            background: Color(246, 248, 252, 255),
            surface: Color(255, 255, 255, 255),
            surface_high: Color(234, 239, 248, 255),
            on_surface: Color(22, 27, 38, 255),
            on_surface_variant: Color(88, 98, 118, 255),
            primary: Color(40, 82, 160, 255),
            on_primary: Color(255, 255, 255, 255),
            primary_container: Color(216, 229, 254, 255),
            on_primary_container: Color(20, 46, 96, 255),
            outline: Color(196, 206, 224, 255),
            divider: Color(224, 230, 240, 255),
            call_green: Color(24, 148, 74, 255),
            on_call_green: Color(255, 255, 255, 255),
            end_red: Color(208, 44, 44, 255),
            on_end_red: Color(255, 255, 255, 255),
            sip_badge: Color(22, 128, 66, 255),
            sip_badge_bg: Color(216, 245, 226, 255),
            warning: Color(164, 104, 12, 255),
            warning_bg: Color(254, 240, 204, 255),
        }
    }

    pub fn for_dark(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }
}

pub fn text_style(size: f32, weight: u16, align: u8) -> TextStyle {
    TextStyle {
        size,
        weight,
        align,
        padding: 0.0,
        ..TextStyle::default()
    }
}

pub fn mono_style(size: f32, weight: u16, align: u8) -> TextStyle {
    TextStyle {
        size,
        weight,
        align,
        padding: 0.0,
        family: bhoo::FontFamily::Monospace,
        ..TextStyle::default()
    }
}
