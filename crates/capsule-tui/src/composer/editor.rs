use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const LIMIT: usize = 16_384;
#[derive(Clone, Default)]
pub(super) struct Editor {
    pub text: String,
    pub cursor: usize,
}

#[derive(Default)]
pub(super) struct Rows {
    pub ranges: Vec<Range<usize>>,
    pub active: usize,
}

impl Editor {
    pub fn from(s: &str) -> Self {
        let mut editor = Editor::default();
        editor.paste(s);
        editor
    }

    pub fn paste(&mut self, s: &str) {
        let mut text = String::new();
        let mut cr = false;
        for c in s.chars().take(LIMIT) {
            if cr && c == '\n' {
                cr = false;
                continue;
            }
            cr = c == '\r';
            match c {
                '\r' | '\n' => text.push('\n'),
                '\t' => text.push(' '),
                '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {}
                c if !c.is_control() => text.push(c),
                _ => {}
            }
        }
        self.replace(self.cursor..self.cursor, &text);
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str) {
        let room = LIMIT.saturating_sub(self.text.len() - range.len());
        let end = text.floor_char_boundary(room.min(text.len()));
        // A pasted prefix that would split a grapheme is omitted entirely.
        let end = if end < text.len() {
            text.grapheme_indices(true)
                .take_while(|(i, _)| *i <= end)
                .last()
                .map_or(0, |(i, _)| i)
        } else {
            end
        };
        self.cursor = range.start + end;
        self.text.replace_range(range, &text[..end]);
        if self.cursor < self.text.len() {
            // Insertion can join a combining mark in the suffix.
            self.cursor = self
                .text
                .grapheme_indices(true)
                .find_map(|(i, _)| (i >= self.cursor).then_some(i))
                .unwrap_or(self.text.len());
        }
    }

    pub fn rows(&self, width: usize) -> Rows {
        let mut rows = Rows::default();
        let w = width.max(1);
        let mut start = 0;
        let mut col = 0;
        for (i, g) in self.text.grapheme_indices(true) {
            if g == "\n" {
                rows.ranges.push(start..i);
                start = i + 1;
                col = 0;
                continue;
            }
            let n = g.width();
            if col > 0 && col + n > w {
                rows.ranges.push(start..i);
                start = i;
                col = 0;
            }
            col += n;
        }
        rows.ranges.push(start..self.text.len());
        rows.active = rows
            .ranges
            .partition_point(|r| r.start <= self.cursor)
            .saturating_sub(1);
        rows
    }

    pub fn point(&mut self, range: &Range<usize>, col: usize) {
        let mut w = 0;
        self.cursor = range.start;
        for g in self.text[range.clone()].graphemes(true) {
            w += g.width();
            if w > col {
                break;
            }
            self.cursor += g.len();
        }
    }

    // Stepping beyond the current logical line delegates to history.
    pub fn vertical(&mut self, up: bool, width: usize) -> bool {
        let rows = self.rows(width);
        let i = rows.active;
        let Some(next) =
            (if up { i.checked_sub(1) } else { Some(i + 1) }).and_then(|n| rows.ranges.get(n))
        else {
            return false;
        };
        let col = self.text[rows.ranges[i].start..self.cursor].width();
        self.point(next, col);
        if self.cursor == next.end
            && self.cursor < self.text.len()
            && !self.text[self.cursor..].starts_with('\n')
        {
            self.cursor = self.previous(false);
        }
        true
    }

    fn previous(&self, word: bool) -> usize {
        let left = &self.text[..self.cursor];
        if word {
            return left
                .unicode_word_indices()
                .next_back()
                .map_or(0, |(i, _)| i);
        }
        left.grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next(&self, word: bool) -> usize {
        let right = &self.text[self.cursor..];
        if word {
            return right
                .unicode_word_indices()
                .next()
                .map_or(self.text.len(), |(i, w)| self.cursor + i + w.len());
        }
        self.cursor + right.graphemes(true).next().map_or(0, str::len)
    }

    pub fn key(&mut self, k: KeyEvent) {
        use KeyCode::*;
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            Left => self.cursor = self.previous(ctrl || alt),
            Right => self.cursor = self.next(ctrl || alt),
            Home if ctrl => self.cursor = 0,
            End if ctrl => self.cursor = self.text.len(),
            Home => self.cursor = self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1),
            End => {
                self.cursor += self.text[self.cursor..]
                    .find('\n')
                    .unwrap_or(self.text.len() - self.cursor)
            }
            Delete => self.replace(self.cursor..self.next(ctrl), ""),
            Backspace => self.replace(self.previous(ctrl || alt)..self.cursor, ""),
            Char('\u{7f}') | Char('w') if ctrl => {
                self.replace(self.previous(true)..self.cursor, "")
            }
            Char('b') if alt => self.cursor = self.previous(true),
            Char('f') if alt => self.cursor = self.next(true),
            Char('u') if ctrl => *self = Self::default(),
            Char('j') if ctrl => self.paste("\n"),
            Enter if alt || ctrl || k.modifiers.contains(KeyModifiers::SHIFT) => self.paste("\n"),
            Char(c) if ctrl == alt => self.paste(c.encode_utf8(&mut [0; 4])),
            _ => {}
        }
    }
}
