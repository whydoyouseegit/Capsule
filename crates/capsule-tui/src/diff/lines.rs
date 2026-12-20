//! Parse Capsule's bounded unified hunks. Never interpret a patch as a command.
use crate::theme::Theme;
use ratatui::{
    style::{Color, Stylize},
    text::{Line, Span},
};
use regex::Regex;
use std::sync::LazyLock;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Same,
    Delete,
    Add,
    Header,
}
pub(super) struct Row {
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub kind: Kind,
    text: String,
}
type Pair = (Option<usize>, Option<usize>);

#[derive(Default)]
pub(super) struct File {
    pub name: String,
    pub rows: Vec<Row>,
    pub pairs: Vec<Pair>,
    pub added: usize,
    pub removed: usize,
    pub widest: usize,
}

fn number(range: Option<&str>) -> usize {
    range
        .and_then(|s| s.get(1..))
        .and_then(|s| s.split(',').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_default()
}

impl File {
    pub fn parse(diff: &str) -> Vec<Self> {
        let mut files = Vec::new();
        let mut old = 0usize;
        let mut new = 0usize;
        let mut hunk = false;
        for raw in diff.lines() {
            if raw.starts_with("diff --git ") {
                hunk = false;
                continue;
            }
            if !hunk {
                if let Some(name) = raw.strip_prefix("+++ b/") {
                    files.push(File {
                        name: name.into(),
                        ..Default::default()
                    });
                    continue;
                }
                if !raw.starts_with("@@ ") {
                    continue;
                }
            }
            let Some(file) = files.last_mut() else {
                continue;
            };
            let mut row = Row {
                old: None,
                new: None,
                text: String::new(),
                kind: Kind::Header,
            };
            if raw.starts_with("@@ ") {
                let mut fields = raw.split_ascii_whitespace().skip(1);
                old = number(fields.next());
                new = number(fields.next());
                hunk = true;
            } else if raw.starts_with('+') {
                row.kind = Kind::Add;
                file.added += 1;
            } else if raw.starts_with('-') {
                row.kind = Kind::Delete;
                file.removed += 1;
            } else if raw.starts_with(' ') {
                row.kind = Kind::Same;
            }
            if matches!(row.kind, Kind::Delete | Kind::Same) {
                row.old = Some(old);
                old = old.saturating_add(1);
            }
            if matches!(row.kind, Kind::Add | Kind::Same) {
                row.new = Some(new);
                new = new.saturating_add(1);
            }
            let content = if row.kind == Kind::Header {
                raw
            } else {
                raw.get(1..).unwrap_or_default()
            };
            row.text = capsule_security::clean(&content.replace('\t', "    "));
            file.widest = file.widest.max(row.text.width());
            file.rows.push(row);
        }
        for f in &mut files {
            f.index();
        }
        files
    }
    pub fn original(name: String, raw: &str) -> Self {
        let mut file = Self {
            name,
            ..Default::default()
        };
        for (n, s) in raw.lines().enumerate() {
            let text = capsule_security::clean(&s.replace('\t', "    "));
            file.widest = file.widest.max(text.width());
            file.rows.push(Row {
                old: Some(n + 1),
                new: None,
                text,
                kind: Kind::Same,
            });
        }
        file
    }
    fn index(&mut self) {
        let mut i = 0;
        while i < self.rows.len() {
            let start = i;
            while i < self.rows.len() && self.rows[i].kind == Kind::Delete {
                i += 1;
            }
            let end = i;
            while i < self.rows.len() && self.rows[i].kind == Kind::Add {
                i += 1;
            }
            if start == i {
                self.pairs.push((Some(i), Some(i)));
                i += 1;
            } else {
                for offset in 0..(i - end).max(end - start) {
                    self.pairs.push((
                        (start + offset < end).then_some(start + offset),
                        (end + offset < i).then_some(end + offset),
                    ));
                }
            }
        }
    }
}

static SYNTAX: LazyLock<Result<Regex, regex::Error>> = LazyLock::new(|| {
    Regex::new(
        r#"(?x)
    (?:\#|//).*$
    | "(?:[^"\\]|\\.)*" | '(?:[^'\\]|\\.)*'
    | \b(?:true|false|null|None|True|False|const|let|var|fn|def|from|import|return|async|await|function|export|class|type|pub|use|RUN|FROM|COPY|EXPOSE|CMD)\b
    | \b[0-9]+(?:\.[0-9]+)*\b
    | [a-zA-Z_][a-zA-Z_0-9-]*:
"#,
    )
});

impl Row {
    pub fn color(&self, t: &Theme) -> Color {
        match self.kind {
            Kind::Add => t.success,
            Kind::Delete => t.error,
            Kind::Header => t.info,
            Kind::Same => t.muted,
        }
    }
    pub fn prefix(&self) -> char {
        match self.kind {
            Kind::Add => '+',
            Kind::Delete => '-',
            Kind::Header => ' ',
            Kind::Same => ' ',
        }
    }
    pub fn code(&self, t: &Theme) -> Line<'_> {
        let text = self.text.as_str();
        let plain = if self.kind == Kind::Same {
            t.secondary
        } else {
            self.color(t)
        };
        let Ok(re) = &*SYNTAX else {
            return Line::from(text).fg(plain);
        };
        if self.kind == Kind::Header || text.len() > 4096 {
            return Line::from(text).fg(plain);
        }
        let mut out: Vec<Span<'_>> = Vec::new();
        let mut end = 0;
        for token in re.find_iter(text) {
            if token.start() > end {
                out.push(text[end..token.start()].fg(plain))
            }
            let s = token.as_str();
            let tone = match s.as_bytes()[0] {
                b'#' | b'/' => t.muted,
                b'"' | b'\'' => t.info,
                b'0'..=b'9' => t.warning,
                _ => t.accent,
            };
            out.push(s.fg(tone));
            end = token.end();
        }
        if end < text.len() {
            out.push(text[end..].fg(plain))
        }
        Line::from(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_view_aligns_changes_without_renumbering() {
        let src = "diff --git a/a b/a\n--- a/a\n+++ b/a\n@@ -5,3 +5,2 @@\n-hello\n-world\n+ok\n rest\ndiff --git a/b b/b\n--- /dev/null\n+++ b/b\n@@ -0,0 +1 @@\n+++ example\n";
        let files = File::parse(src);
        assert_eq!(files.len(), 2);
        let f = &files[0];
        assert_eq!((f.removed, f.added), (2, 1));
        assert_eq!(
            f.pairs,
            vec![
                (Some(0), Some(0)),
                (Some(1), Some(3)),
                (Some(2), None),
                (Some(4), Some(4))
            ]
        );
        assert_eq!((f.rows[4].old, f.rows[4].new), (Some(7), Some(6)));
        assert_eq!(files[1].rows[1].text, "++ example");
        assert!(SYNTAX.is_ok());
    }
}
