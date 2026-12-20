use capsule_runtime::observe::LogLine;
use regex::{Regex, RegexBuilder};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::LazyLock,
    time::{Duration, Instant},
};

const MAX_LINES: usize = 10_000;
const MAX_BYTES: usize = 4 * 1024 * 1024;
pub(super) const LEVELS: [&str; 7] = [
    "All levels",
    "TRACE",
    "DEBUG",
    "INFO",
    "WARN",
    "ERROR",
    "FATAL",
];
static SEVERITY: LazyLock<Result<Regex, regex::Error>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(trace|debug|info|warn(?:ing)?|error|err|fatal|panic|crit(?:ical)?)\b")
});

fn level(text: &str) -> usize {
    match text.to_ascii_lowercase().as_str() {
        "trace" | "10" => 1,
        "debug" | "20" => 2,
        "info" | "30" => 3,
        "warning" | "warn" | "40" => 4,
        "error" | "err" | "50" => 5,
        "fatal" | "panic" | "critical" | "crit" | "60" => 6,
        _ => 0,
    }
}

fn classify(text: &str) -> (usize, Option<String>) {
    if text.starts_with('{')
        && let Ok(Value::Object(mut object)) = serde_json::from_str(text)
    {
        let severity = ["level", "severity", "levelname", "log.level"]
            .iter()
            .filter_map(|k| object.remove(*k))
            .map(|value| match value {
                Value::String(s) => level(&s),
                Value::Number(n) => level(&n.to_string()),
                _ => 0,
            })
            .find(|v| *v != 0)
            .unwrap_or_default();
        let message = ["message", "msg", "event"]
            .iter()
            .find_map(|k| object.get(*k).and_then(Value::as_str));
        return (
            severity,
            message.map(|s| capsule_security::clean(&s.replace(['\r', '\n', '\t'], " "))),
        );
    }
    let severity = SEVERITY
        .as_ref()
        .ok()
        .and_then(|re| re.find(text))
        .map_or(0, |m| level(m.as_str()));
    (severity, None)
}

pub(super) struct Entry {
    pub id: u64,
    pub source: usize,
    pub level: usize,
    pub line: LogLine,
    pub message: Option<String>,
}
impl Entry {
    fn weight(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.line.text.capacity()
            + self.line.timestamp.as_ref().map_or(0, String::capacity)
            + self.message.as_ref().map_or(0, String::capacity)
    }
    pub fn format(&self, names: &[String]) -> String {
        let name = names.get(self.source).map_or("app", String::as_str);
        let severity = if self.level > 0 {
            LEVELS[self.level]
        } else if self.line.stderr {
            "stderr"
        } else {
            "stdout"
        };
        let stamp = self.line.timestamp.as_deref().unwrap_or("-");
        format!("{stamp} [{name}] {severity} {}", self.line.text)
    }
}

#[derive(Default)]
pub(super) struct Filter {
    pub source: Option<usize>,
    pub level: usize,
    pub query: String,
    pub regex: bool,
    matcher: Option<Regex>,
}
impl Filter {
    pub fn set(&mut self, query: &str, regex: bool) -> Result<(), &'static str> {
        if query.len() > 256 {
            return Err("Search is limited to 256 bytes");
        }
        let matcher = if query.is_empty() {
            None
        } else {
            let pattern = if regex {
                query.to_string()
            } else {
                regex::escape(query)
            };
            Some(
                RegexBuilder::new(&pattern)
                    .case_insensitive(true)
                    .size_limit(512 * 1024)
                    .dfa_size_limit(1024 * 1024)
                    .nest_limit(32)
                    .build()
                    .map_err(|_| "Invalid or overly complex regex")?,
            )
        };
        self.matcher = matcher;
        self.regex = regex;
        self.query = query.to_owned();
        Ok(())
    }
    fn matches(&self, e: &Entry) -> bool {
        self.source.is_none_or(|s| s == e.source)
            && (self.level == 0 || self.level == e.level)
            && self
                .matcher
                .as_ref()
                .is_none_or(|re| re.is_match(&e.line.text))
    }
}

#[derive(Default)]
pub(super) struct Buffer {
    rows: VecDeque<Entry>,
    bytes: usize,
    next: u64,
    scan: u64,
    pub visible: VecDeque<u64>,
    pub filter: Filter,
}
impl Buffer {
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn row(&self, id: u64) -> Option<&Entry> {
        let idx = id.checked_sub(self.rows.front()?.id)?;
        self.rows.get(usize::try_from(idx).ok()?)
    }
    pub fn push(&mut self, source: usize, line: LogLine) {
        let (level, message) = classify(&line.text);
        let row = Entry {
            id: self.next,
            source,
            level,
            line,
            message,
        };
        self.next += 1;
        self.bytes += row.weight();
        self.rows.push_back(row);
        while self.bytes > MAX_BYTES || self.rows.len() > MAX_LINES {
            let Some(expired) = self.rows.pop_front() else {
                break;
            };
            self.bytes -= expired.weight();
            if self.visible.front() == Some(&expired.id) {
                self.visible.pop_front();
            }
            self.scan = self.scan.max(expired.id + 1);
        }
    }
    pub fn refresh(&mut self) {
        self.visible.clear();
        self.scan = self.rows.front().map_or(self.next, |e| e.id);
    }
    pub fn filtering(&self) -> bool {
        self.scan != self.next
    }
    // Avoid a synchronous scan of ten thousand rows on each key event.
    pub fn advance(&mut self) -> bool {
        let start = Instant::now();
        let before = self.scan;
        while self.scan < self.next && start.elapsed() < Duration::from_millis(3) {
            let id = self.scan;
            if self.row(id).is_some_and(|e| self.filter.matches(e)) {
                self.visible.push_back(id)
            }
            self.scan += 1;
        }
        before != self.scan
    }
    pub fn index(&self, selected: Option<u64>) -> Option<usize> {
        if self.visible.is_empty() {
            return None;
        }
        let last = self.visible.len() - 1;
        Some(selected.map_or(last, |id| {
            self.visible.partition_point(|v| *v < id).min(last)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn append(b: &mut Buffer, source: usize, text: &str) {
        b.push(
            source,
            LogLine {
                timestamp: None,
                stderr: false,
                text: text.into(),
            },
        )
    }
    #[test]
    fn ring_is_bounded_by_bytes_and_lines() {
        let mut b = Buffer::default();
        for _ in 0..MAX_LINES + 3 {
            append(&mut b, 0, "hi")
        }
        while b.filtering() {
            b.advance();
        }
        assert_eq!(b.len(), MAX_LINES);
        assert_eq!(b.visible.front(), Some(&3));
        for _ in 0..540 {
            append(&mut b, 0, &"x".repeat(8192))
        }
        while b.filtering() {
            b.advance();
        }
        assert!(b.bytes <= MAX_BYTES && b.len() < 512);
        assert_eq!(b.len(), b.visible.len());
    }
    #[test]
    fn invalid_regex_keeps_old_filter_and_json_has_explicit_severity() {
        let mut b = Buffer::default();
        append(&mut b, 0, "error timeout");
        append(&mut b, 1, r#"{"level":30,"msg":"error timeout"}"#);
        append(
            &mut b,
            1,
            r#"{"level":"ERROR","message":"Timeout after 1s"}"#,
        );
        b.filter.source = Some(1);
        b.filter.level = 5;
        assert!(b.filter.set("time.*", true).is_ok());
        assert!(b.filter.set("[", true).is_err());
        while b.filtering() {
            b.advance();
        }
        assert_eq!(b.visible, VecDeque::from([2]));
        assert_eq!(
            b.row(2).and_then(|e| e.message.as_deref()),
            Some("Timeout after 1s")
        );
    }
}
