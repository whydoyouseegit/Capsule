use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Editor {
    pub text: String,
    pub cursor: usize,
    recalled: Option<usize>,
    draft: String,
}

impl Editor {
    pub fn set(&mut self, text: &str) {
        *self = Self::default();
        self.insert(text);
    }
    pub fn insert(&mut self, s: &str) {
        let s: String = s
            .chars()
            .take(16384)
            .filter(|c| *c == '\n' || !c.is_control())
            .collect();
        let end = s.floor_char_boundary(16384usize.saturating_sub(self.text.len()).min(s.len()));
        self.text.insert_str(self.cursor, &s[..end]);
        self.cursor += end;
    }
    pub fn edit(&mut self, k: KeyEvent, history: &[String]) {
        use KeyCode::*;
        let prev = self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = self.cursor
            + self.text[self.cursor..]
                .graphemes(true)
                .next()
                .map_or(0, str::len);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            Left => self.cursor = prev,
            Right => self.cursor = next,
            Home => self.cursor = 0,
            End => self.cursor = self.text.len(),
            Backspace => {
                self.text.drain(prev..self.cursor);
                self.cursor = prev;
            }
            Delete => {
                self.text.drain(self.cursor..next);
            }
            Enter | Char('j')
                if ctrl
                    || k.modifiers
                        .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT) =>
            {
                self.insert("\n")
            }
            Char('u') if ctrl => self.set(""),
            Char(c) if !ctrl && !k.modifiers.contains(KeyModifiers::ALT) => {
                self.insert(&c.to_string())
            }
            Up | Down if !history.is_empty() => {
                if self.recalled.is_none() {
                    self.draft = self.text.clone();
                }
                let start = self.recalled.unwrap_or(history.len());
                let index = if k.code == Up {
                    start.saturating_sub(1)
                } else {
                    (start + 1).min(history.len())
                };
                self.recalled = (index < history.len()).then_some(index);
                self.text = history.get(index).unwrap_or(&self.draft).clone();
                self.cursor = self.text.len();
            }
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_history_and_newlines() {
        let mut e = Editor::default();
        e.insert("a👋🏽");
        e.edit(KeyCode::Backspace.into(), &[]);
        e.edit(
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
            &[],
        );
        e.insert("bc");
        let history = vec!["older".into()];
        e.edit(KeyCode::Up.into(), &history);
        assert_eq!(e.text, "older");
        e.edit(KeyCode::Down.into(), &history);
        assert_eq!(e.text, "a\nbc");
    }
}
