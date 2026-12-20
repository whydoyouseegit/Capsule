use aho_corasick::AhoCorasick;
use regex::Regex;
use std::sync::LazyLock;

pub(crate) const MASK: &str = "<redacted>";

// Every expression captures only the bytes to hide in group 1. Matching the
// original input first prevents a short replacement exposing a longer secret.
static PATTERNS: LazyLock<Result<Vec<Regex>, regex::Error>> = LazyLock::new(|| {
    [
        r"(?is)(-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|\z))",
        r"(?i)\b(?:authorization|proxy-authorization|cookie|set-cookie)[\x22']?\s*[:=]\s*([^\r\n]+)",
        r"(?i)\b(?:bearer|basic)\s+([a-z0-9._+/~=-]+)",
        r#"(?i)\b(?:jdbc:)?(?:postgres(?:ql)?|mysql|mariadb|mssql|redis[s]?|valkey|mongodb|amqp[s]?|oracle|sqlserver|sqlite)(?:\+[a-z0-9_-]+)?://([^\s"'<>]+)"#,
        r#"(?i)\b[a-z][a-z0-9+.-]*://([^\s"'<>/@]+@[^\s"'<>]+)"#,
        r#"(?i)\b[a-z_0-9.-]*(?:pass(?:word|wd)?|pwd|token|secret|session(?:[-_]?id)?|api[-_]?key|(?:access|private|signing|encryption)[-_]?key|credential[s]?|cookie|oauth|auth|connection[-_]?string|database(?:_direct)?_url|direct_url|dsn|_key)[a-z0-9_.-]*["']?[ \t]*(?::|=>|=)[ \t\r\n]*("(?:\\.|[^"\\])*(?:"|\z)|'(?:\\.|[^'\\])*(?:'|\z)|\x60[^\x60]*(?:\x60|\z)|[^\s,;}&]+)"#,
        r#"(?im)^\s*ENV\s+[A-Za-z0-9_]*(?:PASS(?:WORD|WD)?|SECRET|TOKEN|API_KEY|PRIVATE_KEY|AUTH|CREDENTIAL)[A-Za-z0-9_]*[ \t]+([^\r\n]+)"#,
        r#"(?i)--(?:[a-z0-9_-]*(?:password|passwd|secret|token|api-key|credential|private-key|auth|session-id))\s+("[^"]*"|'[^']*'|[^\s]+)"#,
        r"((?:sk-|rk-|sk_live_|sk_test_|rk_live_|rk_test_|xox[baprs]-|github_pat_|gh[pousr]_|glpat-|npm_|AIza|ya29\.|hf_)[A-Za-z0-9_.-]{10,}|(?:AKIA|ASIA|AIDA|AROA)[A-Z0-9]{16}|eyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+|[0-9]{6,12}:[A-Za-z0-9_-]{30,})",
    ]
    .into_iter()
    .map(Regex::new)
    .collect()
});

static ANSI: LazyLock<Result<Regex, regex::Error>> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]"));

/// A request-scoped scrubber. Do not serialize it or include it in diagnostics.
pub struct Redactor {
    known: Option<AhoCorasick>,
    blocked: bool,
}

impl Redactor {
    pub fn new(known: &[String]) -> Self {
        let mut values = Vec::new();
        for value in known.iter().filter(|v| !v.is_empty()) {
            values.push(value.as_str());
            // Also cover drivers that print a password extracted from a URL.
            if let Some((_, rest)) = value.split_once("://")
                && let Some((credentials, _)) = rest.rsplit_once('@')
                && let Some((_, password)) = credentials.split_once(':')
                && !password.is_empty()
            {
                values.push(password);
            }
        }
        let known = (!values.is_empty())
            .then(|| AhoCorasick::new(values))
            .transpose();
        Self {
            blocked: known.is_err(),
            known: known.ok().flatten(),
        }
    }

    pub fn clean(&self, raw: &str) -> String {
        self.redact(raw).0
    }

    pub fn redact(&self, raw: &str) -> (String, usize) {
        self.scrub(raw, false)
    }

    pub(crate) fn clean_lines(&self, raw: &str) -> String {
        self.scrub(raw, true).0
    }

    fn scrub(&self, raw: &str, keep_lines: bool) -> (String, usize) {
        let (Ok(patterns), Ok(ansi)) = (&*PATTERNS, &*ANSI) else {
            return (MASK.into(), 1);
        };
        if self.blocked {
            return (MASK.into(), 1);
        }
        let input: String = ansi
            .replace_all(raw, "")
            .chars()
            .filter(|c| {
                matches!(c, '\n' | '\t')
                    || (!c.is_control()
                        && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
            })
            .collect();

        let mut ranges = Vec::new();
        if let Some(known) = &self.known {
            for m in known.find_overlapping_iter(&input) {
                if ranges.len() >= 8192 {
                    return (MASK.into(), 1);
                }
                ranges.push((m.start(), m.end()));
            }
        }
        for pattern in patterns {
            for m in pattern.captures_iter(&input).filter_map(|m| m.get(1)) {
                if matches!(
                    m.as_str(),
                    "\"\""
                        | "''"
                        | "true"
                        | "false"
                        | "null"
                        | MASK
                        | "required:"
                        | "secret:"
                        | "from:"
                        | "generate:"
                        | "default:"
                ) {
                    continue;
                }
                if ranges.len() >= 8192 {
                    return (MASK.into(), 1);
                }
                ranges.push((m.start(), m.end()));
            }
        }
        if ranges.is_empty() {
            return (input, 0);
        }
        ranges.sort_unstable();
        let mut clean = String::new();
        let mut offset = 0;
        let mut count = 0;
        for (start, end) in ranges {
            if start >= offset {
                clean.push_str(&input[offset..start]);
                clean.push_str(MASK);
                count += 1;
            }
            if keep_lines && end > offset {
                clean.extend(input[start.max(offset)..end].matches('\n'));
            }
            offset = offset.max(end);
        }
        clean.push_str(&input[offset..]);
        (clean, count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_and_known_values() {
        let redactor = Redactor::new(&[
            "a-short-value".into(),
            "redis://:in-url-password@localhost:6379".into(),
        ]);
        let samples = [
            ("DATABASE_URL=postgresql://a-short-value@host/db", "host/db"),
            ("const x = 'mongodb+srv://user:pass@db.local'", "db.local"),
            ("redis://localhost:5699", "localhost"),
            ("Cookie: foo=abc;bar=xyz", "xyz"),
            ("Authorization: Bearer abc.xyz", "abc.xyz"),
            ("api-key: 'not public data'", "public"),
            ("pwd=hidden", "hidden"),
            ("--client-secret this-is-sensitive", "sensitive"),
            ("Bearer 42-abc", "42-abc"),
            (
                "-----BEGIN RSA PRIVATE KEY-----\nprivate data",
                "private data",
            ),
            (
                r#"{"private_key":"escaped\" password", "value":1}"#,
                "password",
            ),
            (
                "Detected in-url-password leaked in exception",
                "in-url-password",
            ),
            ("token=\x1b[32mprivate-data\x1b[0m", "private-data"),
            ("logged a-short-value", "a-short-value"),
            ("123456789:abcdefgh1234567890abcdefgh123456789", "abcdefgh"),
            ("AKIA1234567890123456", "1234567890123456"),
            ("sk-proj-0123456789012345", "proj-"),
            ("eyJhbGciOi.test.signature", "signature"),
            ("session_id=private-identifier", "identifier"),
        ];
        for (raw, secret) in samples {
            let (out, count) = redactor.redact(raw);
            assert!(
                !out.contains(secret) && count > 0,
                "redaction failed for {raw}"
            );
        }
        assert_eq!(
            redactor.clean("process.env.DATABASE_URL\nPORT=8080"),
            "process.env.DATABASE_URL\nPORT=8080"
        );
        assert_eq!(
            redactor
                .redact(
                    "DATABASE_URL:\n  from: services.postgres.url\nSESSION_SECRET:\n  secret: true"
                )
                .1,
            0
        );
    }
}
