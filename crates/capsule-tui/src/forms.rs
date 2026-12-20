use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub fn edit(text: &mut String, k: KeyEvent) {
    match k.code {
        KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => text.clear(),
        KeyCode::Char(c)
            if !c.is_control()
                && !k
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                && text.len() < 4096 =>
        {
            text.push(c)
        }
        KeyCode::Backspace => {
            if let Some((i, _)) = text.grapheme_indices(true).next_back() {
                text.truncate(i)
            }
        }
        _ => {}
    }
}
pub fn paste(text: &mut String, s: &str) {
    for c in s.chars().filter(|c| !c.is_control()) {
        if text.len() >= 4096 {
            break;
        }
        text.push(c)
    }
}
pub fn visible(text: &str, width: u16, secret: bool) -> String {
    let mut value = if secret {
        "*".repeat(text.graphemes(true).count().min(24))
    } else {
        text.to_string()
    };
    let mut n = value.width();
    if n > width as usize {
        let mut start = 0;
        for g in value.graphemes(true) {
            if n <= width as usize {
                break;
            }
            n = n.saturating_sub(g.width());
            start += g.len();
        }
        value.drain(..start);
    }
    value
}
pub fn index(n: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        0
    } else {
        (n as isize + delta).rem_euclid(len as isize) as usize
    }
}
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .collect()
}
pub fn bytes(n: Option<u64>) -> String {
    n.map(|v| {
        if v >= 1 << 30 {
            format!("{:.1} GiB", v as f64 / 1073741824.)
        } else if v >= 1 << 20 {
            format!("{:.0} MiB", v as f64 / 1048576.)
        } else {
            format!("{:.1} KiB", v as f64 / 1024.)
        }
    })
    .unwrap_or_else(|| "-".into())
}
pub fn pct(n: Option<f64>) -> String {
    n.map(|v| format!("{v:.1}%")).unwrap_or_else(|| "-".into())
}
pub fn span(n: Option<u64>) -> String {
    match n {
        Some(t) if t >= 3600 => format!("{}h {}m", t / 3600, t % 3600 / 60),
        Some(t) if t >= 60 => format!("{}m {}s", t / 60, t % 60),
        Some(t) => format!("{t}s"),
        None => "-".into(),
    }
}

pub enum Input {
    Search,
    Source,
    Field(usize),
    WizardKey,
    WizardValue(String),
    EnvKey,
    EnvValue(String),
    Import,
    Service { parent: String, operation: String },
    Setting(usize),
}
impl Input {
    pub fn secret(&self) -> bool {
        matches!(self, Self::EnvValue(_) | Self::WizardValue(_))
    }
    pub fn title(&self) -> String {
        match self {
            Self::Search => "Filter rows",
            Self::Source => "Local directory or GitHub repository",
            Self::Field(i) => crate::wizard::FIELDS[*i],
            Self::WizardKey | Self::EnvKey => "Variable name",
            Self::EnvValue(k) | Self::WizardValue(k) => return format!("Value for {k} (hidden)"),
            Self::Import => "Import environment file path",
            Self::Service { parent, .. } => {
                return format!("Add service to {parent} (postgres:17)");
            }
            Self::Setting(i) => crate::settings::LABELS[*i],
        }
        .to_string()
    }
}
pub enum Dialog {
    Input(Input, String),
    Purge(Box<capsule_core::store::Instance>, String),
    Confirm(String, Box<crate::actions::Job>),
    View(String, Vec<String>, usize),
    Palette(String, usize),
    Themes(usize, String),
    Icons(usize),
    Providers(usize),
}
