//! Semantic palette and user-defined TOML overrides.
use crate::icons::Mode;
use anyhow::{Context, Result, bail, ensure};
use ratatui::style::Color;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

pub const NAMES: [&str; 9] = [
    "capsule-native",
    "midnight",
    "capsule-dark",
    "monochrome",
    "tokyo-night",
    "catppuccin",
    "dracula",
    "light",
    "terminal",
];

pub fn directory() -> Result<PathBuf> {
    Ok(capsule_core::store::root()?.join("themes"))
}
fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
pub fn list() -> Vec<String> {
    let mut names = NAMES.map(String::from).to_vec();
    if let Ok(dir) = directory().and_then(|p| Ok(fs::read_dir(p)?)) {
        for file in dir.flatten().take(128) {
            if let Some(name) = file
                .file_name()
                .to_str()
                .and_then(|f| f.strip_suffix(".toml"))
                .filter(|s| valid(s))
                && !NAMES.contains(&name)
            {
                names.push(name.to_string())
            }
        }
    }
    names
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub bg: Color,
    pub surface: Color,
    pub elevated: Color,
    pub border: Color,
    pub accent: Color,
    pub text: Color,
    pub secondary: Color,
    pub muted: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub info: Color,
    pub input: Color,
    pub selection: Color,
    pub secondary_accent: Color,
    pub icons: Mode,
    pub ascii: bool,
}
fn rgb(h: u32) -> Color {
    Color::Rgb((h >> 16) as u8, (h >> 8) as u8, h as u8)
}
pub(crate) fn adapt(c: Color, depth: &str) -> Color {
    let Color::Rgb(r, g, b) = c else { return c };
    match depth {
        "none" => Color::Reset,
        "256" => {
            let n = |x: u8| match x {
                0..=47 => 0,
                48..=114 => 1,
                115..=154 => 2,
                155..=194 => 3,
                195..=234 => 4,
                _ => 5,
            };
            if r == b && r == g {
                Color::Indexed(232 + (r.saturating_sub(3) / 10).min(23))
            } else {
                Color::Indexed(16 + n(r) * 36 + n(g) * 6 + n(b))
            }
        }
        _ => c,
    }
}
pub fn load(name: &str, depth: &str, ascii: bool, no_color: bool) -> Result<Theme> {
    ensure!(valid(name), "Invalid theme name. Run cap theme list");
    let mut colors = [
        0x101010, 0x181818, 0x212121, 0x333333, 0xa78bfa, 0xf5f5f5, 0xa3a3a3, 0x737373, 0x4ade80,
        0xfbbf24, 0xf87171, 0x60a5fa, 0x1c1c1c, 0x292929, 0xffab62,
    ]
    .map(rgb);
    let range = match name {
        "capsule-native" => {
            colors[5..12].copy_from_slice(
                &[
                    0xf5f1e8, 0xa2a2a2, 0x808080, 0x91d875, 0xffc56b, 0xff6b6b, 0x8cc8ff,
                ]
                .map(rgb),
            );
            [0x101010, 0x181818, 0x292929, 0x303030, 0xd5fa45]
        }
        "midnight" => [0x0d0d10, 0x141418, 0x24232b, 0x383740, 0xc4b5fd],
        "tokyo-night" => [0x17171e, 0x20202a, 0x292938, 0x44435a, 0xbb9af7],
        "catppuccin" => [0x1e1e2e, 0x242435, 0x313244, 0x45475a, 0xcba6f7],
        "dracula" => [0x201f26, 0x282a36, 0x383947, 0x555769, 0xff79c6],
        "light" => {
            colors[5..12].copy_from_slice(
                &[
                    0x19191c, 0x505054, 0x696970, 0x107045, 0x865400, 0xb83131, 0x175eae,
                ]
                .map(rgb),
            );
            colors[14] = rgb(0xb55216);
            [0xf5f5f6, 0xffffff, 0xede9fe, 0xd1d1d6, 0x6d28d9]
        }
        _ => [0x101010, 0x181818, 0x212121, 0x333333, 0xa78bfa],
    };
    colors[..5].copy_from_slice(&range.map(rgb));
    if name != "capsule-native" {
        colors[12] = colors[1];
        colors[13] = colors[2];
    }
    if !NAMES.contains(&name) {
        let path = directory()?.join(format!("{name}.toml"));
        let meta = fs::symlink_metadata(&path).context("Theme not found. Run cap theme list")?;
        ensure!(
            meta.is_file() && !capsule_security::is_link(&meta) && meta.len() <= 8192,
            "Expected a small regular theme file"
        );
        let overrides: std::collections::BTreeMap<String, String> =
            toml::from_str(&fs::read_to_string(path)?)
                .map_err(|_| anyhow::anyhow!("Invalid theme TOML"))?;
        for (token, value) in overrides {
            let idx = [
                "background",
                "surface",
                "elevated",
                "border",
                "accent",
                "text",
                "secondary",
                "muted",
                "success",
                "warning",
                "error",
                "info",
                "input",
                "selection",
                "secondary_accent",
            ]
            .iter()
            .position(|k| *k == token)
            .context("Unknown theme token")?;
            let Some(hex) = value
                .strip_prefix('#')
                .filter(|v| v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()))
            else {
                bail!("Expected a #RRGGBB color")
            };
            colors[idx] = rgb(u32::from_str_radix(hex, 16)?);
        }
    }
    let depth = if no_color || std::env::var_os("NO_COLOR").is_some() || name == "monochrome" {
        "none"
    } else if depth == "auto" {
        if cfg!(windows)
            || std::env::var("COLORTERM").is_ok_and(|v| matches!(v.as_str(), "truecolor" | "24bit"))
        {
            "truecolor"
        } else if std::env::var("TERM")
            .unwrap_or_default()
            .contains("256color")
        {
            "256"
        } else {
            "16"
        }
    } else {
        depth
    };
    if name == "terminal" || depth == "16" {
        use Color::*;
        colors = [
            Reset,
            Reset,
            Reset,
            DarkGray,
            if name == "capsule-native" {
                LightGreen
            } else {
                LightMagenta
            },
            Reset,
            Gray,
            DarkGray,
            Green,
            Yellow,
            Red,
            Cyan,
            Reset,
            DarkGray,
            LightYellow,
        ];
    }
    if depth == "none" {
        colors.fill(Color::Reset)
    }
    let [
        bg,
        surface,
        elevated,
        border,
        accent,
        text,
        secondary,
        muted,
        success,
        warning,
        error,
        info,
        input,
        selection,
        secondary_accent,
    ] = colors.map(|c| adapt(c, depth));
    Ok(Theme {
        bg,
        surface,
        elevated,
        border,
        accent,
        text,
        secondary,
        muted,
        success,
        warning,
        error,
        info,
        input,
        selection,
        secondary_accent,
        icons: Mode::Auto.resolved(ascii),
        ascii,
    })
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub theme: String,
    pub screen: String,
    pub colors: String,
    pub ascii: bool,
    pub nerd_fonts: bool,
    pub icons: Mode,
    pub mascot: bool,
    pub classic: bool,
    pub mouse: bool,
    pub animation: bool,
    pub compact: bool,
    pub refresh_ms: u64,
    pub open_browser: bool,
    pub confirm_stop: bool,
    pub memory: String,
    pub cpu: String,
    pub timeout: Option<u64>,
    pub no_cache: bool,
    pub attempts: u32,
    pub history: bool,
    pub prune: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "capsule-native".into(),
            screen: "home".into(),
            colors: "auto".into(),
            ascii: false,
            nerd_fonts: false,
            icons: Mode::Auto,
            mascot: true,
            classic: false,
            mouse: true,
            animation: true,
            compact: false,
            refresh_ms: 1000,
            open_browser: false,
            confirm_stop: true,
            memory: String::new(),
            cpu: String::new(),
            timeout: None,
            no_cache: false,
            attempts: 3,
            history: true,
            prune: false,
        }
    }
}
impl Settings {
    /// Honor the v0.4.0 switch until the user chooses a mode explicitly.
    pub fn icon_mode(&self) -> Mode {
        if self.icons == Mode::Auto && self.nerd_fonts {
            Mode::Nerd
        } else {
            self.icons
        }
    }
    pub fn set_icons(&mut self, mode: Mode) {
        self.nerd_fonts = false;
        self.icons = mode;
    }
    pub fn path() -> Result<PathBuf> {
        Ok(capsule_core::store::root()?.join("ui.toml"))
    }
    pub fn read() -> Result<Self> {
        let path = Self::path()?;
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let meta = fs::symlink_metadata(&path)?;
        ensure!(
            meta.is_file() && meta.len() <= 16384 && !capsule_security::is_link(&meta),
            "Invalid UI settings file"
        );
        let s: Self = toml::from_str(&fs::read_to_string(path)?)
            .map_err(|_| anyhow::anyhow!("Invalid ui.toml. Using safe defaults"))?;
        ensure!(
            (500..=10000).contains(&s.refresh_ms)
                && (1..=6).contains(&s.attempts)
                && s.timeout.is_none_or(|t| (1..=300).contains(&t)),
            "Invalid UI settings limits"
        );
        Ok(s)
    }
    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        let dir = path.parent().context("No settings directory")?;
        fs::create_dir_all(dir)?;
        let tmp = tempfile::NamedTempFile::new_in(dir)?;
        fs::write(tmp.path(), toml::to_string(self)?)?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_sessions_use_native_home_and_honor_existing_preferences() -> Result<()> {
        let fresh: Settings = toml::from_str("")?;
        assert_eq!(fresh.theme, "capsule-native");
        assert_eq!(fresh.screen, "home");
        assert!(fresh.mascot && !fresh.classic);
        assert_eq!(fresh.icon_mode(), Mode::Auto);

        let mut old: Settings =
            toml::from_str("theme='capsule-dark'\nscreen='dashboard'\nnerd_fonts=true")?;
        assert_eq!(old.icon_mode(), Mode::Nerd);
        old.set_icons(Mode::Auto);
        let restored: Settings = toml::from_str(&toml::to_string(&old)?)?;
        assert_eq!(restored.theme, "capsule-dark");
        assert_eq!(restored.screen, "dashboard");
        assert_eq!(restored.icon_mode(), Mode::Auto);
        assert!(!restored.nerd_fonts);
        Ok(())
    }

    #[test]
    fn native_palette_respects_color_depth_and_opt_out() -> Result<()> {
        let t = load("capsule-native", "truecolor", false, false)?;
        if std::env::var_os("NO_COLOR").is_none() {
            assert_eq!(t.accent, rgb(0xd5fa45));
            assert_eq!(t.secondary_accent, rgb(0xffab62));
            assert_eq!(t.input, rgb(0x1c1c1c));
            assert_eq!(t.selection, rgb(0x292929));
            assert!(matches!(
                load("capsule-native", "256", false, false)?.accent,
                Color::Indexed(_)
            ));
            assert_eq!(
                load("capsule-native", "16", false, false)?.accent,
                Color::LightGreen
            );
        }
        let disabled = load("capsule-native", "truecolor", false, true)?;
        assert_eq!(disabled.input, Color::Reset);
        assert_eq!(disabled.selection, Color::Reset);
        assert_eq!(disabled.secondary_accent, Color::Reset);
        Ok(())
    }

    #[test]
    fn themes_and_invalid_paths() -> Result<()> {
        for name in NAMES {
            assert_eq!(load(name, "256", true, true)?.accent, Color::Reset);
        }
        assert!(load("../file", "16", false, false).is_err());
        assert_eq!(adapt(rgb(0xffffff), "256"), Color::Indexed(255));
        Ok(())
    }
}
