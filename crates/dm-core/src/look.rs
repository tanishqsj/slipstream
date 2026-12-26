//! `rustyfiles` add-on contract: `look.json` v1 schema, live discovery, `#RRGGBB`/`#RRGGBBAA`
//! colour parsing, Graphite fallback palettes, and tolerant CLI argument parsing.
//!
//! Reference: `rustyfiles/docs/addons.md` and `rustyfiles/crates/rf-app/src/addon_look.rs`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Supported `look.json` schema version.
pub const LOOK_VERSION: u32 = 1;

/// Environment variable set by `rustyfiles` when starting an add-on.
pub const ENV_RUSTYFILES_LOOK: &str = "RUSTYFILES_LOOK";

/// RGBA colour in 8-bit sRGB channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgba8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba8 {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn to_u32_rgb(self) -> u32 {
        (u32::from(self.r) << 16) | (u32::from(self.g) << 8) | u32::from(self.b)
    }

    pub fn alpha_f32(self) -> f32 {
        f32::from(self.a) / 255.0
    }
}

/// Parses `#RRGGBB` or `#RRGGBBAA` (leading `#` optional).
pub fn parse_hex_color(raw: &str) -> Option<Rgba8> {
    let s = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    match s.len() {
        6 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some(Rgba8::new(r, g, b, 255))
        }
        8 => {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            let a = u8::from_str_radix(&s[6..8], 16).ok()?;
            Some(Rgba8::new(r, g, b, a))
        }
        _ => None,
    }
}

/// Resolved on-screen theme from `look.json`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    Light,
    #[default]
    Dark,
    Black,
}

impl ThemeMode {
    pub fn is_dark(self) -> bool {
        !matches!(self, Self::Light)
    }
}

/// User theme preference passed via `--theme` or `theme_setting`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeSetting {
    #[default]
    System,
    Light,
    Dark,
    Black,
}

impl ThemeSetting {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            "black" => Self::Black,
            _ => Self::System,
        }
    }
}

/// Window backdrop material reported in `look.json`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowMaterial {
    #[default]
    Mica,
    MicaAlt,
    Acrylic,
    Solid,
    Glass,
}

/// HyperGlass parameters (each 0..=100) from `look.json` when `material == "glass"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlassConfig {
    pub frost: u32,
    pub tint: u32,
    pub refraction: u32,
    pub saturation: u32,
    pub surface: u32,
}

impl Default for GlassConfig {
    fn default() -> Self {
        Self {
            frost: 50,
            tint: 50,
            refraction: 50,
            saturation: 50,
            surface: 50,
        }
    }
}

/// All 15 palette tokens written by `rustyfiles`'s `addon_look.rs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookColors {
    pub window: String,
    pub sidebar: String,
    pub content: String,
    pub card: String,
    pub text: String,
    pub text_secondary: String,
    pub text_tertiary: String,
    pub border: String,
    pub divider: String,
    pub accent: String,
    pub accent_text: String,
    pub hover: String,
    pub pressed: String,
    pub selection: String,
    pub danger: String,
}

impl LookColors {
    /// Graphite dark fallback matching `rustyfiles/themes/graphite/theme.toml` + translucent Mica wash.
    pub fn graphite_dark() -> Self {
        Self {
            window: "#20222666".into(),
            sidebar: "#00000000".into(),
            content: "#1A1C1F73".into(),
            card: "#2A2C31".into(),
            text: "#E6E8EB".into(),
            text_secondary: "#ADB2B8".into(),
            text_tertiary: "#80858C".into(),
            border: "#FFFFFF26".into(),
            divider: "#FFFFFF18".into(),
            accent: "#7CC4B8".into(),
            accent_text: "#0B2621".into(),
            hover: "#FFFFFF12".into(),
            pressed: "#FFFFFF22".into(),
            selection: "#7CC4B83D".into(),
            danger: "#FF7B72".into(),
        }
    }

    /// Graphite light fallback matching `rustyfiles/themes/graphite/theme.toml`.
    pub fn graphite_light() -> Self {
        Self {
            window: "#ECEEF04D".into(),
            sidebar: "#00000000".into(),
            content: "#F7F8F980".into(),
            card: "#FFFFFF".into(),
            text: "#1D2125".into(),
            text_secondary: "#4B5259".into(),
            text_tertiary: "#61686F".into(),
            border: "#1D212533".into(),
            divider: "#1D212522".into(),
            accent: "#2B7A6E".into(),
            accent_text: "#FFFFFF".into(),
            hover: "#1D21250D".into(),
            pressed: "#1D21251A".into(),
            selection: "#2B7A6E26".into(),
            danger: "#B3261E".into(),
        }
    }

    /// Opaque OLED black fallback matching `rustyfiles` `ThemePref::Black`.
    pub fn oled_black() -> Self {
        Self {
            window: "#000000".into(),
            sidebar: "#000000".into(),
            content: "#000000".into(),
            card: "#141414".into(),
            text: "#FFFFFF".into(),
            text_secondary: "#FFFFFFB8".into(),
            text_tertiary: "#FFFFFF80".into(),
            border: "#FFFFFF24".into(),
            divider: "#FFFFFF1F".into(),
            accent: "#60CDFF".into(),
            accent_text: "#000000E6".into(),
            hover: "#FFFFFF14".into(),
            pressed: "#FFFFFF1F".into(),
            selection: "#FFFFFF1C".into(),
            danger: "#FF99A4".into(),
        }
    }

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self::graphite_light(),
            ThemeMode::Dark => Self::graphite_dark(),
            ThemeMode::Black => Self::oled_black(),
        }
    }
}

/// Complete `look.json` v1 payload written by `rustyfiles`.
/// Unknown future fields are ignored automatically per `docs/addons.md`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LookConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default)]
    pub theme_setting: ThemeSetting,
    #[serde(default = "default_lang")]
    pub language: String,
    #[serde(default = "default_accent")]
    pub accent: String,
    #[serde(default = "default_font")]
    pub font: String,
    #[serde(default = "default_text_percent")]
    pub text_percent: u16,
    #[serde(default)]
    pub material: WindowMaterial,
    #[serde(default)]
    pub glass: Option<GlassConfig>,
    #[serde(default = "LookColors::graphite_dark")]
    pub colors: LookColors,
}

fn default_version() -> u32 {
    LOOK_VERSION
}

fn default_lang() -> String {
    "en".to_string()
}

fn default_accent() -> String {
    "#7CC4B8".to_string()
}

fn default_font() -> String {
    "Segoe UI Variable Text".to_string()
}

fn default_text_percent() -> u16 {
    100
}

impl Default for LookConfig {
    fn default() -> Self {
        Self::fallback(ThemeMode::Dark)
    }
}

impl LookConfig {
    pub fn fallback(mode: ThemeMode) -> Self {
        let colors = LookColors::for_mode(mode);
        let accent = colors.accent.clone();
        let material = if mode == ThemeMode::Black {
            WindowMaterial::Solid
        } else {
            WindowMaterial::Mica
        };
        Self {
            version: LOOK_VERSION,
            theme: mode,
            theme_setting: match mode {
                ThemeMode::Light => ThemeSetting::Light,
                ThemeMode::Dark => ThemeSetting::Dark,
                ThemeMode::Black => ThemeSetting::Black,
            },
            language: default_lang(),
            accent,
            font: default_font(),
            text_percent: 100,
            material,
            glass: None,
            colors,
        }
    }

    /// Clamped text scale factor derived from `text_percent` (75%..=125%).
    pub fn text_scale(&self) -> f32 {
        (self.text_percent.clamp(75, 125) as f32) / 100.0
    }

    /// Effective window material (Black theme is always opaque solid, matching `rustyfiles`).
    pub fn effective_material(&self) -> WindowMaterial {
        if self.theme == ThemeMode::Black {
            WindowMaterial::Solid
        } else {
            self.material
        }
    }
}

/// Discovers `look.json` using `rustyfiles`'s exact contract:
/// 1. `RUSTYFILES_LOOK` environment variable when set and pointing to a file.
/// 2. Two directories above the executable (`<addons_root>\look.json`).
pub fn discover_look_path(env_override: Option<&Path>, exe_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = env_override.filter(|p| !p.as_os_str().is_empty()) {
        return Some(p.to_path_buf());
    }
    let dir = exe_dir?;
    // Layout: <addons_root>\<id>\<version>\slipstream.exe
    let candidate = dir.parent()?.parent()?.join("look.json");
    candidate.is_file().then_some(candidate)
}

/// Loads and validates `look.json` from disk.
pub fn load_look_file(path: &Path) -> Result<LookConfig, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let mut cfg: LookConfig =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid look.json {}: {e}", path.display()))?;
    if cfg.text_percent == 0 {
        cfg.text_percent = 100;
    }
    Ok(cfg)
}

/// Parsed command-line arguments supporting `rustyfiles`'s launch contract.
/// Unknown arguments are ignored silently per `docs/addons.md`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchArgs {
    pub theme: Option<ThemeSetting>,
    pub lang: Option<String>,
    pub open_settings: bool,
    pub add_url: Option<String>,
    pub watch: Option<(String, usize)>,
    pub serve: bool,
    pub data_dir: Option<PathBuf>,
    pub downloads_dir: Option<PathBuf>,
    pub register_host: bool,
    pub unregister_host: bool,
    pub register_torrents: bool,
    pub unregister_torrents: bool,
    pub torrent_path: Option<PathBuf>,
    pub uninstall: bool,
    pub native_host: bool,
}

impl LaunchArgs {
    pub fn parse<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let tokens: Vec<String> = args.into_iter().map(Into::into).collect();
        let mut out = Self::default();
        let mut i = 0;
        while i < tokens.len() {
            let tok = tokens[i].as_str();
            match tok {
                "serve" if i == 0 => out.serve = true,
                "--theme" => {
                    if let Some(val) = tokens.get(i + 1) {
                        out.theme = Some(ThemeSetting::parse(val));
                        i += 1;
                    }
                }
                "--lang" => {
                    if let Some(val) = tokens.get(i + 1) {
                        out.lang = Some(val.clone());
                        i += 1;
                    }
                }
                "--data" => {
                    if let Some(val) = tokens.get(i + 1) {
                        out.data_dir = Some(PathBuf::from(val));
                        i += 1;
                    }
                }
                "--downloads" => {
                    if let Some(val) = tokens.get(i + 1) {
                        out.downloads_dir = Some(PathBuf::from(val));
                        i += 1;
                    }
                }
                "--add" => {
                    if let Some(val) = tokens.get(i + 1) {
                        out.add_url = Some(val.clone());
                        i += 1;
                    }
                }
                "--watch" => {
                    if let (Some(gid), Some(file_str)) = (tokens.get(i + 1), tokens.get(i + 2)) {
                        let idx = file_str.parse::<usize>().unwrap_or(1);
                        out.watch = Some((gid.clone(), idx));
                        i += 2;
                    }
                }
                "--settings" => out.open_settings = true,
                "--register" => out.register_host = true,
                "--unregister" => out.unregister_host = true,
                "--register-torrents" => out.register_torrents = true,
                "--unregister-torrents" => out.unregister_torrents = true,
                "--uninstall" => out.uninstall = true,
                "--native-host" => out.native_host = true,
                other => {
                    if let Some(v) = other.strip_prefix("--theme=") {
                        out.theme = Some(ThemeSetting::parse(v));
                    } else if let Some(v) = other.strip_prefix("--lang=") {
                        out.lang = Some(v.to_string());
                    } else if let Some(v) = other.strip_prefix("--add=") {
                        out.add_url = Some(v.to_string());
                    } else if other.starts_with("chrome-extension://") {
                        out.native_host = true;
                    } else if other.to_ascii_lowercase().ends_with(".torrent") && !other.starts_with('-') {
                        out.torrent_path = Some(PathBuf::from(other));
                    } else if other.to_ascii_lowercase().starts_with("magnet:?") {
                        out.add_url = Some(other.to_string());
                    }
                    // All other unknown flags are ignored quietly per rustyfiles docs/addons.md.
                }
            }
            i += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rustyfiles_look_json_example() {
        let sample = r##"{
            "version": 1,
            "theme": "dark",
            "theme_setting": "system",
            "language": "tr",
            "accent": "#29F7FF",
            "font": "Segoe UI Variable Text",
            "text_percent": 112,
            "material": "glass",
            "glass": { "frost": 50, "tint": 50, "refraction": 50, "saturation": 50, "surface": 50 },
            "future_unknown_field": true,
            "colors": {
                "window": "#20202066",
                "sidebar": "#00000000",
                "content": "#14141473",
                "card": "#2C2C2C",
                "text": "#FFFFFFF0",
                "text_secondary": "#FFFFFFB3",
                "text_tertiary": "#FFFFFF75",
                "border": "#FFFFFF14",
                "divider": "#FFFFFF12",
                "accent": "#29F7FF",
                "accent_text": "#000000E6",
                "hover": "#FFFFFF0F",
                "pressed": "#FFFFFF1A",
                "selection": "#FFFFFF16",
                "danger": "#FF99A4"
            }
        }"##;
        let cfg: LookConfig = serde_json::from_str(sample).unwrap();
        assert_eq!(cfg.version, 1);
        assert_eq!(cfg.theme, ThemeMode::Dark);
        assert_eq!(cfg.language, "tr");
        assert_eq!(cfg.material, WindowMaterial::Glass);
        assert!((cfg.text_scale() - 1.12).abs() < 0.001);
        assert_eq!(parse_hex_color(&cfg.colors.window), Some(Rgba8::new(0x20, 0x20, 0x20, 0x66)));
        assert_eq!(parse_hex_color(&cfg.accent), Some(Rgba8::new(0x29, 0xF7, 0xFF, 0xFF)));
    }

    #[test]
    fn parses_launch_args_and_ignores_unknown_flags() {
        let parsed = LaunchArgs::parse([
            "--theme",
            "dark",
            "--lang",
            "en",
            "--future-flag",
            "--add",
            "https://example.com/a.zip",
        ]);
        assert_eq!(parsed.theme, Some(ThemeSetting::Dark));
        assert_eq!(parsed.lang.as_deref(), Some("en"));
        assert_eq!(parsed.add_url.as_deref(), Some("https://example.com/a.zip"));

        let serve = LaunchArgs::parse(["serve", "--data", "C:\\data", "--downloads", "C:\\dl"]);
        assert!(serve.serve);
        assert_eq!(serve.data_dir.as_deref(), Some(Path::new("C:\\data")));
        assert_eq!(serve.downloads_dir.as_deref(), Some(Path::new("C:\\dl")));

        let uninstall = LaunchArgs::parse(["--uninstall"]);
        assert!(uninstall.uninstall);
    }
}
