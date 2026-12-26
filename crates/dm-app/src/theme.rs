//! Maps `dm_core::LookConfig` (`rustyfiles` `look.json` v1) directly to GPUI `Hsla` tokens.

use dm_core::{LookConfig, Rgba8, WindowMaterial, parse_hex_color};
use gpui::{Hsla, Rgba, WindowBackgroundAppearance, rgb};

#[derive(Clone, Debug)]
pub struct ThemePalette {
    pub dark: bool,
    pub window_bg: Hsla,
    pub sidebar_bg: Hsla,
    pub content_bg: Hsla,
    pub card_bg: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    pub text_tertiary: Hsla,
    pub border: Hsla,
    pub divider: Hsla,
    pub accent: Hsla,
    pub accent_text: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub selection: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
    pub success: Hsla,
    pub font_family: String,
    pub text_scale: f32,
}

impl ThemePalette {
    pub fn from_look(look: &LookConfig) -> Self {
        let dark = look.theme.is_dark();
        let c = &look.colors;
        let glass_surface = look.glass.map(|g| (g.surface.min(100) as f32) / 100.0);

        let mut window_bg = hex_to_hsla(&c.window, rgb(0x202226).into());
        let mut content_bg = hex_to_hsla(&c.content, rgb(0x1A1C1F).into());
        if look.effective_material() == WindowMaterial::Glass
            && let Some(surface) = glass_surface
        {
            window_bg.a = (window_bg.a * (0.4 + surface * 0.9)).clamp(0.08, 0.95);
            content_bg.a = (content_bg.a * (0.4 + surface * 0.9)).clamp(0.10, 0.95);
        }

        Self {
            dark,
            window_bg,
            sidebar_bg: hex_to_hsla(&c.sidebar, hsla_rgba(0, 0, 0, 0)),
            content_bg,
            card_bg: hex_to_hsla(&c.card, rgb(0x2A2C31).into()),
            text: hex_to_hsla(&c.text, rgb(0xE6E8EB).into()),
            text_secondary: hex_to_hsla(&c.text_secondary, rgb(0xADB2B8).into()),
            text_tertiary: hex_to_hsla(&c.text_tertiary, rgb(0x80858C).into()),
            border: hex_to_hsla(&c.border, hsla_rgba(255, 255, 255, 38)),
            divider: hex_to_hsla(&c.divider, hsla_rgba(255, 255, 255, 24)),
            accent: hex_to_hsla(&look.accent, hex_to_hsla(&c.accent, rgb(0x7CC4B8).into())),
            accent_text: hex_to_hsla(&c.accent_text, rgb(0x0B2621).into()),
            hover: hex_to_hsla(&c.hover, hsla_rgba(255, 255, 255, 18)),
            pressed: hex_to_hsla(&c.pressed, hsla_rgba(255, 255, 255, 34)),
            selection: hex_to_hsla(&c.selection, hsla_rgba(124, 196, 184, 61)),
            danger: hex_to_hsla(&c.danger, rgb(0xFF7B72).into()),
            warning: if dark { rgb(0xF5B971).into() } else { rgb(0xB86E00).into() },
            success: if dark { rgb(0x57D188).into() } else { rgb(0x1D7A43).into() },
            font_family: if look.font.trim().is_empty() {
                "Segoe UI Variable Text".to_string()
            } else {
                look.font.clone()
            },
            text_scale: look.text_scale(),
        }
    }

    pub fn px_scaled(&self, base: f32) -> f32 {
        (base * self.text_scale).round()
    }

    pub fn to_rf_ui_theme(&self, material: WindowMaterial) -> rf_ui::Theme {
        let rf_mat = match material {
            WindowMaterial::Mica => rf_ui::look::Material::Mica,
            WindowMaterial::MicaAlt => rf_ui::look::Material::MicaAlt,
            WindowMaterial::Acrylic => rf_ui::look::Material::Acrylic,
            WindowMaterial::Solid => rf_ui::look::Material::Solid,
            WindowMaterial::Glass => rf_ui::look::Material::Glass,
        };
        rf_ui::Theme {
            dark: self.dark,
            material: rf_mat,
            card: self.card_bg,
            text: self.text,
            text_secondary: self.text_secondary,
            border: self.border,
            accent: self.accent,
            font_family: gpui::SharedString::from(self.font_family.clone()),
            animations: dm_win32::system_animations_enabled,
        }
    }
}

pub fn window_background_for(material: WindowMaterial) -> WindowBackgroundAppearance {
    match material {
        WindowMaterial::Mica => WindowBackgroundAppearance::MicaBackdrop,
        WindowMaterial::MicaAlt => WindowBackgroundAppearance::MicaAltBackdrop,
        WindowMaterial::Acrylic => WindowBackgroundAppearance::Blurred,
        WindowMaterial::Glass => WindowBackgroundAppearance::Transparent,
        WindowMaterial::Solid => WindowBackgroundAppearance::Opaque,
    }
}

fn hex_to_hsla(raw: &str, fallback: Hsla) -> Hsla {
    parse_hex_color(raw)
        .map(|Rgba8 { r, g, b, a }| {
            let rgba = Rgba {
                r: f32::from(r) / 255.0,
                g: f32::from(g) / 255.0,
                b: f32::from(b) / 255.0,
                a: f32::from(a) / 255.0,
            };
            rgba.into()
        })
        .unwrap_or(fallback)
}

fn hsla_rgba(r: u8, g: u8, b: u8, a: u8) -> Hsla {
    let rgba = Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: f32::from(a) / 255.0,
    };
    rgba.into()
}
