//! The Home command line. Completions only edit text or emit a typed request.
//! Execution and confirmation belong to the application, never to the editor.
mod catalog;
mod editor;
mod render;
#[cfg(test)]
mod tests;

use capsule_context::Redactor;
pub(crate) use catalog::help;
use catalog::{COMMANDS, rank};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use editor::Editor;
use ratatui::layout::Rect;
use std::ops::Range;

#[derive(Clone, Copy, Default)]
pub(crate) struct Choices<'a> {
    pub apps: &'a [(String, String, String, u16)],
    pub themes: &'a [String],
    pub models: &'a [String],
    pub model: &'a str,
    pub context: &'a str,
    pub selected: &'a str,
    pub docker: bool,
    pub ai: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    None,
    Submit(String),
    ThemePreview(String),
    ThemeCancel,
    Models,
    Help,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Menu {
    Commands,
    Projects,
    Mentions,
    Themes,
    Models,
    History,
}
struct Query<'a> {
    menu: Menu,
    value: &'a str,
    replace: Range<usize>,
}
impl Query<'_> {
    fn matches(&self, c: Choices<'_>, history: &[String]) -> Vec<usize> {
        let mut results = Vec::new();
        let mut add = |idx, label: &str, hint: &str| {
            let score = rank(label, self.value).or_else(|| {
                (!hint.is_empty())
                    .then(|| rank(hint, self.value))
                    .flatten()
                    .map(|n| 100_000 + n)
            });
            if let Some(score) = score {
                results.push((score, idx))
            }
        };
        match self.menu {
            Menu::Commands => {
                for (i, cmd) in COMMANDS.iter().enumerate() {
                    add(i, cmd.name, cmd.description)
                }
            }
            Menu::Projects | Menu::Mentions => {
                for (i, (name, framework, ..)) in c.apps.iter().enumerate() {
                    add(i, name, framework)
                }
            }
            Menu::Themes => {
                for (i, n) in c.themes.iter().enumerate() {
                    add(i, n, "")
                }
            }
            Menu::Models => {
                for (i, n) in c.models.iter().enumerate() {
                    add(i, n, "")
                }
            }
            Menu::History => {
                for (i, s) in history.iter().enumerate().rev() {
                    add(i, s, "")
                }
            }
        }
        results.sort_by_key(|&(score, i)| {
            let prefer_selected =
                self.menu == Menu::Projects && self.value.is_empty() && c.apps[i].0 == c.selected;
            (score, !prefer_selected)
        });
        results.into_iter().map(|(_, i)| i).collect()
    }
}

#[derive(Default)]
pub(crate) struct Composer {
    input: Editor,
    history: Vec<String>,
    recall: Option<usize>,
    draft: Editor,
    search: Option<Editor>,
    closed: bool,
    row: usize,
    navigated: bool,
    preview: bool,
    width: usize,
    menu_hits: Vec<(Rect, usize)>,
    field_hits: Vec<(Rect, Range<usize>)>,
    hint_hits: Vec<(Rect, char)>,
}

/// Session-only recall. Reject sensitive syntax in addition to the shared
/// credential patterns. A pasted environment block should never become history.
pub(crate) fn safe_history(text: &str) -> bool {
    if text.is_empty()
        || text.len() > 2048
        || text.contains('=')
        || text.contains("://") && text.contains(['@', '?', '#'])
        || text.chars().any(|c| c.is_control() && c != '\n')
    {
        return false;
    }
    let lower = text.to_lowercase();
    if [
        "password",
        "passwd",
        "private key",
        "private_key",
        "api key",
        "api_key",
        "api-key",
        "apikey",
        "credential",
        "secret",
        "authorization",
        "cookie",
        "token",
        "bearer",
        "пароль",
        "секрет",
        "токен",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        return false;
    }
    !text
        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'))
        .any(|part| part.len() > 32)
        && Redactor::new(&[]).clean(text) == text
}

impl Composer {
    pub fn text(&self) -> &str {
        &self.input.text
    }
    pub fn set(&mut self, text: &str) {
        self.clear();
        self.input = Editor::from(text)
    }
    pub fn history(&self) -> &[String] {
        &self.history
    }
    pub fn clear(&mut self) {
        let history = std::mem::take(&mut self.history);
        *self = Self {
            history,
            width: self.width,
            ..Self::default()
        };
    }
    pub fn paste(&mut self, text: &str) {
        self.recall = None;
        self.search.as_mut().unwrap_or(&mut self.input).paste(text);
        self.reset();
    }
    fn reset(&mut self) {
        self.closed = false;
        self.row = 0;
        self.navigated = false;
        self.menu_hits.clear();
        self.field_hits.clear();
        self.hint_hits.clear();
    }
    fn query(&self) -> Option<Query<'_>> {
        if let Some(search) = &self.search {
            return Some(Query {
                menu: Menu::History,
                value: &search.text,
                replace: 0..self.input.text.len(),
            });
        }
        if self.closed {
            return None;
        }
        let input = &self.input.text;
        let cursor = self.input.cursor;
        let left = &input[..cursor];
        let start = left.rfind(char::is_whitespace).map_or(0, |i| {
            i + left[i..].chars().next().map_or(0, char::len_utf8)
        });
        let end = cursor
            + input[cursor..]
                .find(char::is_whitespace)
                .unwrap_or(input.len() - cursor);
        if let Some(value) = left[start..].strip_prefix('@') {
            return Some(Query {
                menu: Menu::Mentions,
                value,
                replace: start..end,
            });
        }
        let slash = left.strip_prefix('/')?;
        if input.contains('\n') {
            return None;
        }
        let stop = slash.find(char::is_whitespace).unwrap_or(slash.len());
        let command = &slash[..stop];
        let rest = &slash[stop..];
        let value = rest.trim_start();
        if value.contains(char::is_whitespace) {
            return None;
        }
        let command_type = match command {
            "theme" => Some(Menu::Themes),
            "model" => Some(Menu::Models),
            _ if COMMANDS.iter().any(|c| c.name == command && c.project()) => Some(Menu::Projects),
            _ => None,
        };
        if let Some(menu) = command_type
            && cursor == input.len()
        {
            Some(Query {
                menu,
                value,
                replace: cursor - value.len()..cursor,
            })
        } else if rest.is_empty() {
            Some(Query {
                menu: Menu::Commands,
                value: command,
                replace: 0..end,
            })
        } else {
            None
        }
    }
    pub fn menu_open(&self) -> bool {
        self.query().is_some()
    }
    fn restore_theme(&mut self) -> Outcome {
        if std::mem::take(&mut self.preview) {
            Outcome::ThemeCancel
        } else {
            Outcome::None
        }
    }
    fn result(&mut self) -> Outcome {
        let text = self.text().trim().to_owned();
        if text.is_empty() {
            return Outcome::None;
        }
        if safe_history(&text) {
            self.history.retain(|v| v != &text);
            if self.history.len() >= 100 {
                self.history.remove(0);
            }
            self.history.push(text.clone());
        }
        self.clear();
        Outcome::Submit(text)
    }
    fn recall(&mut self, up: bool) {
        if self.history.is_empty() {
            return;
        }
        self.reset();
        if self.recall.is_none() {
            self.draft = self.input.clone()
        }
        let pos = self.recall.unwrap_or(self.history.len());
        let idx = if up {
            pos.saturating_sub(1)
        } else {
            (pos + 1).min(self.history.len())
        };
        self.recall = (idx < self.history.len()).then_some(idx);
        self.input = self
            .history
            .get(idx)
            .map_or_else(|| self.draft.clone(), |s| Editor::from(s));
        self.closed = true;
    }
    fn select(&mut self, c: Choices<'_>, delta: isize) -> Outcome {
        let Some(q) = self.query() else {
            return Outcome::None;
        };
        let indices = q.matches(c, &self.history);
        let menu = q.menu;
        if indices.is_empty() {
            return Outcome::None;
        }
        self.row = crate::forms::index(self.row, delta, indices.len());
        self.navigated = true;
        if menu == Menu::Themes {
            self.preview = true;
            return Outcome::ThemePreview(c.themes[indices[self.row]].clone());
        }
        Outcome::None
    }

    fn complete(&mut self, c: Choices<'_>, submit: bool) -> Outcome {
        let Some(q) = self.query() else {
            return self.result();
        };
        let indices = q.matches(c, &self.history);
        let menu = q.menu;
        let Some(&i) = indices.get(self.row) else {
            return match menu {
                Menu::History => Outcome::None,
                Menu::Models if q.value.is_empty() => Outcome::Models,
                _ if submit => self.result(),
                _ => Outcome::None,
            };
        };
        let replace = q.replace;
        match menu {
            Menu::Commands => {
                let cmd = &COMMANDS[i];
                let exact = cmd.name == q.value;
                if submit
                    && !self.navigated
                    && !exact
                    && !q.value.is_empty()
                    && !cmd.name.starts_with(q.value)
                {
                    // A misspelling must not silently trigger a different operation.
                    return self.result();
                }
                if submit && exact && !self.navigated {
                    return self.result();
                }
                let gap = if cmd.args.is_empty() { "" } else { " " };
                self.input.replace(replace, &format!("/{}{gap}", cmd.name));
                self.reset();
                if cmd.name == "model" {
                    return Outcome::Models;
                }
                if submit && cmd.args.is_empty() {
                    return self.result();
                }
                if cmd.args.is_empty() {
                    self.closed = true
                }
            }
            Menu::History => {
                self.input = Editor::from(&self.history[i]);
                self.reset();
                self.search = None;
                self.closed = true;
                self.recall = Some(i);
            }
            Menu::Mentions => {
                let name = &c.apps[i].0;
                let gap = if replace.end == self.input.text.len() {
                    " "
                } else {
                    ""
                };
                self.input.replace(replace, &format!("@{name}{gap}"));
                self.reset();
            }
            Menu::Projects | Menu::Themes | Menu::Models => {
                if submit && !self.navigated && menu == Menu::Projects && q.value.is_empty() {
                    return self.result();
                }
                let candidate = match menu {
                    Menu::Projects => &c.apps[i].0,
                    Menu::Themes => &c.themes[i],
                    _ => &c.models[i],
                };
                if submit && !self.navigated && !q.value.is_empty() && q.value != candidate {
                    return self.result();
                }
                let gap = if self.input.text[..replace.start].ends_with(char::is_whitespace) {
                    ""
                } else {
                    " "
                };
                self.input.replace(replace, &format!("{gap}{candidate}"));
                self.reset();
                self.closed = true;
                if submit {
                    return self.result();
                }
                if menu == Menu::Themes {
                    self.preview = true;
                    return Outcome::ThemePreview(candidate.clone());
                }
            }
        }
        Outcome::None
    }
    pub fn edit(&mut self, k: KeyEvent, c: Choices<'_>) -> Outcome {
        use KeyCode::*;
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let menu = self.menu_open();
        let plain = !k
            .modifiers
            .intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL | KeyModifiers::ALT);
        match k.code {
            Char('\x03' | 'c' | 'C') if k.code == Char('\x03') || ctrl => {
                let empty = self.input.text.is_empty() && self.search.is_none();
                let restore = self.restore_theme();
                self.clear();
                if empty {
                    return Outcome::Cancel;
                }
                return restore;
            }
            Esc => {
                self.search = None;
                self.closed = true;
                self.menu_hits.clear();
                return self.restore_theme();
            }
            Char('r') if ctrl => {
                if self.search.is_some() {
                    return self.select(c, 1);
                }
                self.search = Some(Editor::default());
                self.reset();
                return self.restore_theme();
            }
            Char('?') if self.input.text.is_empty() && self.search.is_none() => {
                return Outcome::Help;
            }
            Up | Down if menu => return self.select(c, if k.code == Up { -1 } else { 1 }),
            Up | Down => {
                let up = k.code == Up;
                if self.recall.is_some()
                    || !self
                        .input
                        .vertical(up, if self.width == 0 { 70 } else { self.width })
                {
                    self.recall(up);
                }
                return Outcome::None;
            }
            Tab if menu => return self.complete(c, false),
            Tab if self.closed => {
                self.reset();
                return Outcome::None;
            }
            Enter if plain => return self.complete(c, true),
            _ => {}
        }
        let model_before = self.text().trim_end() == "/model";
        self.search.as_mut().unwrap_or(&mut self.input).key(k);
        self.recall = None;
        self.reset();
        if self.search.is_none() && !model_before && self.text() == "/model" {
            return Outcome::Models;
        }
        if let Some(q) = self.query()
            && q.menu == self::Menu::Themes
            && let Some(i) = q.matches(c, &self.history).first()
        {
            self.preview = true;
            return Outcome::ThemePreview(c.themes[*i].clone());
        }
        self.restore_theme()
    }
    pub fn mouse(&mut self, m: MouseEvent, c: Choices<'_>) -> Outcome {
        let pos = (m.column, m.row).into();
        match m.kind {
            MouseEventKind::ScrollUp if self.menu_open() => self.select(c, -1),
            MouseEventKind::ScrollDown if self.menu_open() => self.select(c, 1),
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some((_, c)) = self.hint_hits.iter().find(|(r, _)| r.contains(pos)) {
                    if *c == '?' {
                        return Outcome::Help;
                    }
                    if *c == '@'
                        && self.input.cursor > 0
                        && !self.input.text[..self.input.cursor].ends_with(char::is_whitespace)
                    {
                        self.input.paste(" ");
                    }
                    let ch = *c;
                    self.paste(&ch.to_string());
                    return self.restore_theme();
                }
                if let Some((_, row)) = self.menu_hits.iter().find(|(r, _)| r.contains(pos)) {
                    let again = self.navigated && self.row == *row;
                    self.row = *row;
                    self.navigated = true;
                    if self.query().is_some_and(|q| q.menu == Menu::Themes) {
                        if again {
                            return self.complete(c, true);
                        }
                        return self.select(c, 0);
                    }
                    return self.complete(c, false);
                }
                if let Some((r, range)) = self.field_hits.iter().find(|(r, _)| r.contains(pos)) {
                    self.input
                        .point(range, m.column.saturating_sub(r.x) as usize);
                    self.reset();
                }
                self.restore_theme()
            }
            _ => Outcome::None,
        }
    }
}
