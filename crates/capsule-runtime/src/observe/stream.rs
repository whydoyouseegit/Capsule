use super::*;
use bollard::container::LogOutput;
use capsule_context::Redactor;
use serde_json::Value;

// A queue can only receive complete, filtered messages. Do not retain Docker
// frames or the container's environment in UI history or error strings.
const MAX_RAW: usize = 64 * 1024;
const MAX_OUTPUT: usize = 8192;

#[derive(Clone, Debug)]
pub struct LogLine {
    pub timestamp: Option<String>,
    pub stderr: bool,
    pub text: String,
}

fn sensitive(key: &str) -> bool {
    let key = key.to_ascii_uppercase().replace('-', "_");
    policy::secret(&key)
        || key.contains("COOKIE")
        || key.contains("SESSION")
        || matches!(
            key.as_str(),
            "PWD" | "PASS" | "ACCESSKEY" | "AWS_ACCESS_KEY_ID"
        )
}

fn structured(value: Value, r: &Redactor) -> Value {
    match value {
        Value::Array(values) => {
            Value::Array(values.into_iter().map(|v| structured(v, r)).collect())
        }
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .map(|(key, value)| {
                    let filtered = if sensitive(&key) {
                        Value::String("<redacted>".into())
                    } else {
                        structured(value, r)
                    };
                    (r.clean(&key), filtered)
                })
                .collect(),
        ),
        Value::String(s) => Value::String(r.clean(&s)),
        // A numeric PIN or identifier can be a secret too.
        scalar if r.redact(&scalar.to_string()).1 != 0 => Value::String("<redacted>".into()),
        scalar => scalar,
    }
}

fn split_timestamp(line: &str) -> (Option<String>, &str) {
    if let Some((time, rest)) = line.split_once(' ')
        && time.len() <= 40
        && unix_time(time).is_some()
    {
        (Some(time.into()), rest)
    } else {
        (None, line)
    }
}

#[derive(Default)]
struct Framer {
    pending: Vec<u8>,
    overflow: bool,
    private: bool,
}

impl Framer {
    fn take(&mut self, stderr: bool, r: &Redactor) -> LogLine {
        let overflow = std::mem::take(&mut self.overflow);
        let bytes = std::mem::take(&mut self.pending);
        let line = String::from_utf8_lossy(&bytes);
        let (timestamp, body) = split_timestamp(&line);
        let boundary = body.contains("PRIVATE KEY-----");
        let text = if self.private || boundary {
            self.private = !(boundary && body.contains("-----END "));
            "<private key redacted>".into()
        } else if overflow {
            "<oversized record withheld>".into()
        } else if body.trim_start().starts_with(['{', '['])
            && let Ok(v) = serde_json::from_str::<Value>(body)
        {
            structured(v, r).to_string()
        } else {
            r.clean(body)
        };
        let mut text = policy::clean(&text.replace('\t', "    "));
        if text.len() > MAX_OUTPUT {
            text.truncate(text.floor_char_boundary(MAX_OUTPUT - 3));
            text.push_str("...");
        }
        LogLine {
            timestamp,
            stderr,
            text,
        }
    }

    async fn feed(
        &mut self,
        bytes: &[u8],
        stderr: bool,
        r: &Redactor,
        sink: &mpsc::Sender<LogLine>,
    ) -> Result<()> {
        for fragment in bytes.split_inclusive(|c| *c == b'\n') {
            let available = MAX_RAW - self.pending.len();
            self.pending
                .extend_from_slice(&fragment[..fragment.len().min(available)]);
            self.overflow |= fragment.len() > available;
            if fragment.ends_with(b"\n") {
                sink.send(self.take(stderr, r))
                    .await
                    .context("Log viewer closed")?;
            }
        }
        Ok(())
    }
}

impl Engine {
    /// Follow exactly one owned container. Pass only secret application key
    /// names, never values. Service credentials are discovered from inspect.
    pub async fn follow_logs(
        &self,
        d: &Deployment,
        secret_keys: &[String],
        service: Option<&Managed>,
        sink: mpsc::Sender<LogLine>,
    ) -> Result<()> {
        let (id, redactor) = {
            let info = self.watched(d, service).await?;
            let mut secrets = Vec::new();
            for entry in info.config.and_then(|c| c.env).unwrap_or_default() {
                if let Some((k, v)) = entry.split_once('=')
                    && (sensitive(k) || secret_keys.iter().any(|key| key == k) || v.contains("://"))
                {
                    secrets.extend(v.lines().filter(|part| !part.is_empty()).map(str::to_owned));
                }
            }
            (
                info.id.context("Missing container identity")?,
                Redactor::new(&secrets),
            )
        };
        let options = LogsOptionsBuilder::default()
            .stdout(true)
            .stderr(true)
            .timestamps(true)
            .tail("400")
            .follow(true)
            .build();
        let mut stream = self.docker.logs(&id, Some(options));
        let mut output = Framer::default();
        let mut error = Framer::default();
        while let Some(row) = stream.next().await {
            match row? {
                LogOutput::StdErr { message } => {
                    error.feed(&message, true, &redactor, &sink).await?
                }
                LogOutput::StdOut { message } | LogOutput::Console { message } => {
                    output.feed(&message, false, &redactor, &sink).await?
                }
                LogOutput::StdIn { .. } => (),
            }
        }
        for (mut partial, stderr) in [(output, false), (error, true)] {
            if !partial.pending.is_empty() {
                sink.send(partial.take(stderr, &redactor))
                    .await
                    .context("Log viewer closed")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn before_queue_filter_handles_split_secrets_json_and_multiline_keys() -> Result<()> {
        let mut f = Framer::default();
        let r = Redactor::new(&["protected-fragment".into()]);
        let (tx, mut rx) = mpsc::channel(10);
        f.feed(b"2026-01-01T12:00:00.001Z protected-", false, &r, &tx)
            .await?;
        assert!(rx.try_recv().is_err());
        f.feed(b"fragment \x1b[31mcolor\x1b[0m\n{\"level\":\"error\",\"password\":\"private\",\"details\":{\"cookie\":\"private\"}}\n-----BEGIN PRIVATE KEY-----\nprivate\n-----END PRIVATE KEY-----\npublic\n",false,&r,&tx).await?;
        let first = rx.try_recv()?;
        assert_eq!(first.timestamp.as_deref(), Some("2026-01-01T12:00:00.001Z"));
        assert_eq!(first.text, "<redacted> color");
        let json = rx.try_recv()?.text;
        assert!(!json.contains("private"));
        assert_eq!(serde_json::from_str::<Value>(&json)?["level"], "error");
        for _ in 0..3 {
            assert_eq!(rx.try_recv()?.text, "<private key redacted>")
        }
        assert_eq!(rx.try_recv()?.text, "public");
        Ok(())
    }

    #[tokio::test]
    async fn overlong_fragments_are_never_partially_exposed() -> Result<()> {
        let (tx, mut rx) = mpsc::channel(2);
        let mut f = Framer::default();
        let r = Redactor::new(&[]);
        f.feed(&vec![b'a'; MAX_RAW + 256], true, &r, &tx).await?;
        f.feed(b"secret\nnext\n", true, &r, &tx).await?;
        assert_eq!(rx.try_recv()?.text, "<oversized record withheld>");
        assert_eq!(rx.try_recv()?.text, "next");
        Ok(())
    }

    #[test]
    fn structured_values_are_scrubbed_after_decoding() {
        let r = Redactor::new(&["884192".into(), "secret-value".into()]);
        let row = structured(
            serde_json::json!({"pin":884192, "level":30, "msg":"secret-value", "child":{"api-key":"hello"}}),
            &r,
        );
        assert_eq!(row["level"], 30);
        assert_eq!(row["pin"], "<redacted>");
        assert_eq!(row["msg"], "<redacted>");
        assert_eq!(row["child"]["api-key"], "<redacted>");
    }
}
