//! Terminal symbols and the two-pixel-per-cell Capsule mark.
use crate::theme::Theme;
use anyhow::{Result, bail};
use ratatui::{Frame, layout::Rect, style::Color};
use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Auto,
    Nerd,
    Unicode,
    Ascii,
    None,
}

impl Mode {
    pub const ALL: [Self; 5] = [
        Self::Auto,
        Self::Nerd,
        Self::Unicode,
        Self::Ascii,
        Self::None,
    ];

    pub fn parse(name: &str) -> Result<Self> {
        for mode in Self::ALL {
            if mode.name().eq_ignore_ascii_case(name) {
                return Ok(mode);
            }
        }
        bail!("Choose auto, nerd, unicode, ascii or none")
    }
    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Nerd => "nerd",
            Self::Unicode => "unicode",
            Self::Ascii => "ascii",
            Self::None => "none",
        }
    }

    /// ASCII presentation overrides font-specific glyphs, but never opt-outs.
    pub fn resolved(self, ascii: bool) -> Self {
        match self {
            Self::None => Self::None,
            _ if ascii => Self::Ascii,
            Self::Auto => Self::Unicode,
            other => other,
        }
    }

    pub fn width(self, icon: Icon) -> usize {
        self.glyph(icon).width()
    }

    /// Keep adjacent text aligned across the fallback and patched fonts.
    pub fn slot(self, icon: Icon) -> String {
        let glyph = self.glyph(icon);
        if glyph.is_empty() {
            return String::new();
        }
        format!(
            "{glyph}{}",
            " ".repeat(2usize.saturating_sub(self.width(icon)))
        )
    }
}

// Code points from https://github.com/ryanoasis/nerd-fonts/blob/master/glyphnames.json.
// Only the explicit Nerd setting uses the private-use area. A terminal cannot
// reliably tell a client whether the selected font implements these glyphs.
macro_rules! registry {
    ($($icon:ident: $label:literal, $nerd:literal, $unicode:literal, $ascii:literal;)+) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq)]
        pub enum Icon { $($icon),+ }
        impl Icon {
            pub const ALL:&'static [Self] = &[$(Self::$icon),+];
            pub const fn label(self) -> &'static str {
                match self { $(Self::$icon => $label),+ }
            }
        }
        impl Mode {
            pub const fn glyph(self, icon: Icon) -> &'static str {
                match self {
                    Self::Nerd => match icon { $(Icon::$icon => $nerd),+ },
                    Self::Auto | Self::Unicode => match icon { $(Icon::$icon => $unicode),+ },
                    Self::Ascii => match icon { $(Icon::$icon => $ascii),+ },
                    Self::None => "",
                }
            }
        }
    }
}
registry! {
    Capsule: "Capsule", "\u{f487}", "◈", "<>";
    GitHub: "GitHub", "\u{f09b}", "◉", "@";
    Branch: "Git branch", "\u{f126}", "⑂", "Y";
    Folder: "Folder", "\u{f07b}", "▱", "/";
    File: "File", "\u{f15b}", "▤", "-";
    Docker: "Docker", "\u{e7b0}", "▦", "D";
    Container: "Container", "\u{f1b2}", "□", "#";
    Terminal: "Terminal", "\u{f120}", "›", ">";
    Database: "Database", "\u{f1c0}", "▥", "D";
    Postgres: "PostgreSQL", "\u{e76e}", "P", "P";
    MySql: "MySQL", "\u{e704}", "M", "M";
    MongoDb: "MongoDB", "\u{e7a4}", "◊", "M";
    Redis: "Redis", "\u{e76d}", "▰", "R";
    Node: "Node.js", "\u{e719}", "⬡", "N";
    Python: "Python", "\u{e73c}", "π", "P";
    Rust: "Rust", "\u{e7a8}", "R", "R";
    Go: "Go", "\u{e724}", "G", "G";
    JavaScript: "JavaScript", "\u{e781}", "J", "J";
    TypeScript: "TypeScript", "\u{e8ca}", "T", "T";
    React: "React", "\u{e7ba}", "◎", "R";
    Next: "Next.js", "\u{e83e}", "N", "N";
    Settings: "Settings", "\u{f013}", "≡", "=";
    Cpu: "CPU", "\u{f2db}", "▣", "C";
    Memory: "Memory", "\u{efc5}", "▥", "M";
    Network: "Network", "\u{ef09}", "⇅", "^";
    Storage: "Storage", "\u{f0a0}", "▰", "D";
    Search: "Search", "\u{f002}", "⌕", "/";
    Logs: "Logs", "\u{f4ed}", "≣", "=";
    Environment: "Environment", "\u{f1de}", "∷", "$";
    Secret: "Secret", "\u{f023}", "∗", "*";
    Ai: "Intelligence", "\u{ee0d}", "✦", "*";
    Model: "Model", "\u{ee9c}", "◇", "M";
    Patch: "Patch", "\u{f440}", "±", "+";
    Download: "Download", "\u{f019}", "↓", "v";
    Upload: "Upload", "\u{f093}", "↑", "^";
    Start: "Start", "\u{f04b}", "▸", ">";
    Stop: "Stop", "\u{f04d}", "▪", "#";
    Restart: "Restart", "\u{f2f1}", "↻", "R";
    Delete: "Delete", "\u{f1f8}", "×", "x";
    Success: "Success", "\u{f00c}", "✓", "+";
    Warning: "Warning", "\u{f071}", "!", "!";
    Error: "Error", "\u{f06a}", "×", "x";
    Info: "Information", "\u{f05a}", "i", "i";
    Running: "Running", "\u{f111}", "●", "*";
    Loading: "Loading", "\u{f110}", "◌", "~";
    Dashboard: "Dashboard", "\u{eeb2}", "▦", "#";
    Home: "Home", "\u{f015}", "⌂", "~";
    History: "History", "\u{f1da}", "↶", "H";
    Help: "Help", "\u{f128}", "?", "?";
    Chat: "Chat", "\u{f086}", "»", ">";
    Test: "Test", "\u{f0c3}", "⊕", "T";
    Theme: "Theme", "\u{efcc}", "◐", "T";
    Exit: "Exit", "\u{f08b}", "↪", "Q";
    Clear: "Clear", "\u{f12d}", "⌫", "-";
    Cache: "Cache", "\u{f0a0}", "▧", "#";
    Context: "Context", "\u{f02d}", "▤", "=";
    Projects: "Projects", "\u{f07c}", "▱", "/";
    Fix: "Fix", "\u{f0ad}", "✧", "+";
    Menu: "Menu", "\u{f0c9}", "≡", "=";
    Health: "Health", "\u{f004}", "∿", "~";
    Open: "Open", "\u{f08e}", "↗", ">";
    Provider: "Provider", "\u{f1e6}", "⊙", "@";
    Service: "Service", "\u{f233}", "▥", "S";
    Monitor: "Monitor", "\u{f201}", "▴", "^";
}
impl Icon {
    pub fn stack(name: &str) -> Self {
        match name
            .split_ascii_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "postgres" | "postgresql" => Self::Postgres,
            "mysql" | "mariadb" => Self::MySql,
            "mongo" | "mongodb" => Self::MongoDb,
            "redis" | "valkey" => Self::Redis,
            "next" | "next.js" | "nextjs" => Self::Next,
            "react" | "react.js" => Self::React,
            "node" | "node.js" | "nodejs" | "express" | "express.js" => Self::Node,
            "python" | "flask" | "fastapi" | "django" => Self::Python,
            "js" | "javascript" | "vite" => Self::JavaScript,
            "ts" | "typescript" => Self::TypeScript,
            "rust" | "cargo" => Self::Rust,
            "go" | "golang" => Self::Go,
            "docker" | "dockerfile" | "compose" => Self::Docker,
            _ => Self::Container,
        }
    }
}

/// Two vertical pixels per terminal cell, with the taller ear at the left.
const MASK: [&[u8; 12]; 12] = [
    b"  ##        ",
    b" ####       ",
    b" ####   ##  ",
    b" ####  #### ",
    b" ########## ",
    b"############",
    b"###o####o###",
    b"###o####o###",
    b"############",
    b"############",
    b" ########## ",
    b"  ########  ",
];

fn shade(from: Color, to: Color, x: u16) -> Color {
    let mix = |l: u8, r: u8| ((u16::from(l) * (11 - x) + u16::from(r) * x + 5) / 11) as u8;
    match (from, to) {
        (Color::Rgb(r, g, b), Color::Rgb(rr, gg, bb)) => {
            Color::Rgb(mix(r, rr), mix(g, gg), mix(b, bb))
        }
        (Color::Indexed(l @ 16..=231), Color::Indexed(r @ 16..=231)) => {
            let digit = |n: u8| mix((l - 16) / n % 6, (r - 16) / n % 6);
            Color::Indexed(16 + digit(36) * 36 + digit(6) * 6 + digit(1))
        }
        _ if x < 6 => from,
        _ => to,
    }
}

pub fn mascot(f: &mut Frame<'_>, area: Rect, t: &Theme) {
    let r = area.intersection(f.area());
    if r.width < 12 || r.height < 6 {
        return;
    }
    for y in 0..6 {
        for x in 0..12 {
            let top = MASK[2 * y as usize][x as usize];
            let bottom = MASK[2 * y as usize + 1][x as usize];
            let glyph = match (top, bottom) {
                (b' ', b' ') => continue,
                (b'o', _) if t.ascii => "o",
                (b'o', _) if t.accent == Color::Reset => " ",
                (_, b' ') if t.ascii => "'",
                (b' ', _) if t.ascii => "_",
                _ if t.ascii => "#",
                (_, b' ') => "▀",
                (b' ', _) => "▄",
                _ => "█",
            };
            let color = if top == b'o' && !t.ascii && t.accent != Color::Reset {
                Color::Black
            } else {
                shade(t.secondary_accent, t.accent, x)
            };
            f.buffer_mut()[(r.x + x, r.y + y)]
                .set_symbol(glyph)
                .set_fg(color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn registry_modes_preserve_cell_alignment() -> Result<()> {
        for mode in Mode::ALL {
            assert_eq!(Mode::parse(mode.name())?, mode);
            for &icon in Icon::ALL {
                let symbol = mode.glyph(icon);
                assert!(!symbol.chars().any(|c| c.is_control()));
                assert_eq!(
                    mode.slot(icon).width(),
                    if mode == Mode::None { 0 } else { 2 },
                    "{}",
                    icon.label()
                );
                assert_eq!(symbol.is_empty(), mode == Mode::None);
                if mode == Mode::Ascii {
                    assert!(symbol.is_ascii())
                }
                if mode == Mode::Auto {
                    assert_eq!(symbol, Mode::Unicode.glyph(icon))
                }
            }
        }
        assert!(Mode::parse("emoji").is_err());
        assert_eq!(Mode::Nerd.resolved(true), Mode::Ascii);
        assert_eq!(Mode::None.resolved(true), Mode::None);
        assert_eq!(Icon::stack("Next.js 15"), Icon::Next);
        Ok(())
    }

    #[test]
    fn native_mark_handles_no_color_ascii_and_tiny_frames() -> Result<()> {
        let start = Color::Rgb(255, 171, 98);
        let end = Color::Rgb(213, 250, 69);
        assert_eq!(shade(start, end, 0), start);
        assert_eq!(shade(start, end, 11), end);
        assert_eq!(shade(start, end, 5), Color::Rgb(236, 207, 85));
        for ascii in [true, false] {
            let theme = theme::load("capsule-native", "truecolor", ascii, true)?;
            let mut term = Terminal::new(TestBackend::new(12, 6))?;
            term.draw(|f| {
                mascot(f, f.area(), &theme);
                mascot(f, Rect::new(100, 50, 12, 6), &theme);
            })?;
            let buffer = term.backend().buffer();
            assert_ne!(buffer[(2, 0)].symbol(), " ");
            assert_eq!(buffer[(8, 0)].symbol(), " ");
            assert_eq!(buffer[(3, 3)].symbol(), if ascii { "o" } else { " " });
            assert_eq!(buffer[(8, 3)].symbol(), buffer[(3, 3)].symbol());
            assert!(
                buffer
                    .content
                    .iter()
                    .all(|c| c.fg == Color::Reset && c.bg == Color::Reset)
            );
        }
        Ok(())
    }
}
