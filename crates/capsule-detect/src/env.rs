use super::{Config, read};
use anyhow::{Result, ensure};
use capsule_security as policy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub type Variables = BTreeMap<String, Variable>;
pub type Values = BTreeMap<String, String>;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Variable {
    pub requirement: String,
    pub sensitivity: String,
    pub state: String,
    pub scope: String,
    pub from: Option<String>,
    pub required: bool,
    pub secret: bool,
    pub generate: bool,
    pub classification: String,
    pub sources: BTreeSet<String>,
    #[serde(skip)]
    pub default: Option<String>,
}

impl Variable {
    pub fn classify(&mut self, k: &str) {
        self.secret |= policy::secret(k) || self.generate;
        if self.scope.is_empty() {
            self.scope = if k.starts_with("VITE_") || k.starts_with("NEXT_PUBLIC_") {
                "Build"
            } else {
                "Runtime"
            }
            .into();
        }
        self.requirement = if self.required {
            "Required"
        } else if self.default.is_some()
            || self.sources.contains("capsule.yaml")
            || self.sources.contains("Dockerfile ENV")
        {
            "Optional"
        } else {
            "Unknown"
        }
        .into();
        self.sensitivity = if self.secret { "Secret" } else { "Public" }.into();
        if self.state.is_empty() {
            self.state = if self.default.is_some() {
                "Provided"
            } else {
                "Missing"
            }
            .into();
        }
        self.classification = if self.generate {
            "Generated"
        } else if self.secret {
            "Secret"
        } else if self.required {
            "Required"
        } else if self.default.is_some()
            || self.sources.contains("capsule.yaml")
            || self.sources.contains("Dockerfile ENV")
        {
            "Optional"
        } else {
            "Unknown"
        }
        .to_owned();
    }
}

pub fn dotenv(data: &str) -> Result<Values> {
    let mut vars = Values::new();
    for (index, line) in data.trim_start_matches('\u{feff}').lines().enumerate() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let Some((k, v)) = s.strip_prefix("export ").unwrap_or(s).split_once('=') else {
            anyhow::bail!("Expected KEY=value at line {}", index + 1)
        };
        let k = policy::key(k.trim())?;
        let mut v = v.trim();
        if v.starts_with(['\'', '"']) {
            let quote = &v[..1];
            let end = v[1..]
                .rfind(quote)
                .map(|p| p + 1)
                .ok_or_else(|| anyhow::anyhow!("Unclosed quote at line {}", index + 1))?;
            let rest = v[end + 1..].trim();
            ensure!(
                rest.is_empty() || rest.starts_with('#'),
                "Unexpected suffix at line {}",
                index + 1
            );
            v = &v[1..end];
        } else if let Some((before, _)) = v.split_once(" #") {
            v = before.trim_end();
        }
        ensure!(
            !v.contains('\0') && v.len() <= 32768,
            "Invalid value for {k}"
        );
        ensure!(
            vars.insert(k.clone(), v.into()).is_none(),
            "Duplicate variable {k}. Keep one value per key"
        );
    }
    Ok(vars)
}

pub fn discover(
    dir: &Path,
    files: &[String],
    cfg: &Config,
    mut vars: Variables,
) -> Result<Variables> {
    let assign =
        Regex::new(r"(?m)^\s*(?:export[ \t]+)?([A-Za-z_][A-Za-z_0-9]*)[ \t]*=[ \t]*([^\r\n]*)")?;
    for file in [".env.example", ".env.sample", ".env.template"] {
        if let Some(data) = read(dir, file)? {
            for c in assign.captures_iter(&data) {
                let k = policy::key(&c[1])?;
                let v = vars.entry(k.clone()).or_default();
                v.sources.insert(file.into());
                let raw = c[2].trim().trim_matches(['"', '\'']);
                let placeholder = raw.is_empty()
                    || raw.starts_with(['<', '$'])
                    || raw.starts_with("your")
                    || raw.contains("changeme");
                v.required |= placeholder || policy::secret(&k);
                if !v.required
                    && matches!(
                        k.as_str(),
                        "DEBUG" | "PORT" | "HOST" | "NODE_ENV" | "LOG_LEVEL"
                    )
                    && raw.len() < 65
                    && raw
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                {
                    v.default = Some(raw.into());
                }
            }
        }
    }
    let code = Regex::new(
        r#"(?x)(?:\b(?:process\.env|import\.meta\.env)(?:\.|\[\s*['"])|\bos\.(?:getenv\s*\(|environ(?:\.get\s*\(|\[))\s*['"])([A-Za-z_][A-Za-z_0-9]*)"#,
    )?;
    for file in files.iter().filter(|s| {
        s.rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(
                ext,
                "js" | "cjs" | "mjs" | "ts" | "tsx" | "jsx" | "py" | "vue" | "svelte"
            )
        })
    }) {
        let Some(data) = read(dir, file)? else {
            continue;
        };
        for c in code.captures_iter(&data) {
            let k = policy::key(&c[1])?;
            let v = vars.entry(k.clone()).or_default();
            let scope = capsule_services::detect::scope(file);
            if v.sources.is_empty() || scope == "Runtime" || v.scope == "Test" {
                v.scope = scope.into();
            }
            if v.sources.len() < 16 {
                v.sources.insert(policy::clean(file));
            }
            let remaining = &data[c.get(0).map(|m| m.end()).unwrap_or(data.len())..];
            let suffix = remaining.trim_start_matches(['"', '\'', ']', ' ']);
            let has_fallback = suffix.starts_with([','])
                || suffix.starts_with("||")
                || suffix.starts_with("??")
                || c[0].starts_with("os.getenv") && suffix.starts_with(") or ");
            if scope == "Runtime"
                && !has_fallback
                && (c[0].contains("environ[") || policy::secret(&k))
                && v.default.is_none()
            {
                v.required = true;
            }
        }
        ensure!(
            vars.len() <= 512,
            "Too many environment variables. Select a smaller --path"
        );
    }
    for (k, r) in &cfg.environment {
        let v = vars.entry(k.clone()).or_default();
        v.sources.insert("capsule.yaml".into());
        v.from = r.from.clone();
        v.secret = r.secret
            || r.from
                .as_ref()
                .is_some_and(|s| s.ends_with(".url") || s.ends_with(".password"));
        v.generate = r.generate;
        v.required = r.required || r.generate || r.from.is_some();
        v.default = r.default.clone();
    }
    for (k, v) in &mut vars {
        if k.starts_with("VITE_") || k.starts_with("NEXT_PUBLIC_") {
            v.scope = "Build".into();
        }
        v.classify(k);
    }
    Ok(vars)
}

pub fn missing(vars: &Variables, values: &Values) -> Vec<String> {
    vars.iter()
        .filter(|(k, v)| v.required && values.get(*k).is_none_or(String::is_empty))
        .map(|(k, _)| k.clone())
        .collect()
}
