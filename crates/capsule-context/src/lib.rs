//! Collect a small, untrusted evidence bundle without executing repository code.
mod index;
mod redact;
mod scan;

use anyhow::{Result, ensure};
pub use redact::Redactor;
use serde::Serialize;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Debug, Serialize)]
pub struct Context {
    pub text: String,
    pub files: Vec<String>,
    pub log_lines: usize,
    pub redactions: usize,
    pub estimated_tokens: usize,
}

// Three UTF-8 bytes per estimated token. This is a byte ceiling, not a
// provider-specific tokenizer. Include separators and JSON escaping.
fn clip(text: &str, bytes: usize) -> String {
    if text.len() <= bytes {
        return text.into();
    }
    let end = text.floor_char_boundary(bytes.saturating_sub(3));
    format!("{}…", &text[..end])
}

// Avoid carrying arbitrary nested values from environment maps. The detector
// already skips defaults, but other sources of metadata may not.
fn clean_metadata(v: &Value, r: &Redactor, depth: usize) -> Value {
    if depth > 16 {
        return Value::Null;
    }
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .filter_map(|(k, v)| {
                    let lower = k.to_ascii_lowercase();
                    if matches!(
                        lower.as_str(),
                        "defaults" | "default" | "values" | "credentials" | "secrets" | "env_file"
                    ) {
                        return None;
                    }
                    let value = if matches!(
                        lower.as_str(),
                        "env" | "environment" | "variables" | "environment_variables"
                    ) {
                        let mut keys: Vec<String> = match v {
                            Value::Object(m) => m.keys().cloned().collect(),
                            Value::Array(a) => a
                                .iter()
                                .filter_map(|entry| {
                                    entry.as_str().or_else(|| entry.get("name")?.as_str())
                                })
                                .map(|s| s.split('=').next().unwrap_or("").to_owned())
                                .collect(),
                            _ => Vec::new(),
                        };
                        keys.retain(|name| capsule_security::key(name).is_ok());
                        json!(keys.iter().map(|name| r.clean(name)).collect::<Vec<_>>())
                    } else if capsule_security::secret(k)
                        || lower.contains("cookie")
                        || lower.contains("session")
                    {
                        json!(redact::MASK)
                    } else {
                        clean_metadata(v, r, depth + 1)
                    };
                    Some((r.clean(k), value))
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(
            a.iter()
                .take(128)
                .map(|v| clean_metadata(v, r, depth + 1))
                .collect(),
        ),
        Value::String(s) => Value::String(r.clean(s)),
        _ => v.clone(),
    }
}

fn strings_within(text: &str, bytes: usize) -> String {
    let mut s = clip(text, bytes);
    while s.len() > 3 && json!(s).to_string().len() > bytes {
        s = clip(&s, s.len() * 3 / 4);
    }
    s
}

/// Build a JSON payload. Treat every field as untrusted evidence. Caller
/// policy and user permissions must be sent independently of this payload.
pub fn collect(
    root: &Path,
    cache_dir: &Path,
    question: &str,
    metadata: &Value,
    logs: &str,
    redactor: &Redactor,
    limit: usize,
) -> Result<Context> {
    ensure!(
        limit >= 64,
        "Context limit is too small for a JSON envelope"
    );
    ensure!(
        question.len() <= 65_536
            && logs.len() <= 2_097_152
            && metadata.to_string().len() <= 2_097_152,
        "AI input exceeds the local safety limit. Shorten the question, metadata or log window"
    );
    let budget = limit.min(1_000_000) * 3;
    let question = redactor.clean(question);
    let facts = clean_metadata(metadata, redactor, 0);
    let facts = if facts.to_string().len() > budget / 4 {
        json!({"excerpt":strings_within(&facts.to_string(),budget/4)})
    } else {
        facts
    };
    let logs = redactor.clean(logs);
    let mut used = 0;
    let mut lines: Vec<String> = logs
        .lines()
        .rev()
        .take(128)
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| {
            let line = clip(line, (budget / 16).clamp(64, 1024));
            let size = json!(&line).to_string().len() + 1;
            if used + size > budget / 4 {
                return None;
            }
            used += size;
            Some(line)
        })
        .collect();
    lines.reverse();
    let mut bundle = json!({
        "question":strings_within(&question,budget/4),
        "facts":facts,
        "untrusted_logs":lines,
        "untrusted_files":[]
    });
    let mut files = Vec::new();
    let mut remaining = budget.saturating_sub(bundle.to_string().len());
    ensure!(
        bundle.to_string().len() <= budget,
        "Increase the context limit for this request"
    );
    if remaining > 64 {
        let selected = scan::candidates(root, cache_dir)?;
        let query = format!("{question}\n{}", lines.join("\n"));
        // A caller can disable persistence by choosing no cache path. Never
        // create the index inside the project, even through a linked parent.
        let canonical_root = root.canonicalize()?;
        let index_dir = if cache_dir.is_absolute()
            && cache_dir
                .ancestors()
                .find_map(|p| p.canonicalize().ok())
                .is_some_and(|p| !p.starts_with(&canonical_root))
            && !cache_dir
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            cache_dir
        } else {
            Path::new("")
        };
        let ranked = index::rank(selected, &query, &facts, index_dir)?;
        let mut snippets = Vec::new();
        for file in ranked {
            if files.len() >= 12 || remaining < 48 {
                break;
            }
            let path = redactor.clean(&file.path);
            if path != file.path {
                continue;
            }
            let snippet = file.excerpt(
                redactor,
                &query,
                (budget / 5).min(remaining.saturating_sub(1)),
            );
            let size = snippet.to_string().len() + 1;
            if !snippet.is_null() && size <= remaining {
                remaining -= size;
                files.push(path);
                snippets.push(snippet);
            }
        }
        bundle["untrusted_files"] = Value::Array(snippets);
    }
    let text = bundle.to_string();
    ensure!(text.len() <= budget, "Context exceeded its byte limit");
    Ok(Context {
        files,
        log_lines: lines.len(),
        redactions: text.matches(redact::MASK).count(),
        estimated_tokens: text.len().div_ceil(3),
        text,
    })
}
