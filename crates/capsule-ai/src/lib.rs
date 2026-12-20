//! Provider-neutral transport and local intelligence settings.
pub mod diagnosis;
mod ledger;
pub mod providers;
mod session;
use anyhow::{Context, Result, bail, ensure};
pub use ledger::Ledger;
use serde::{Deserialize, Serialize};
pub use session::{Provider, Request, Session, Transport};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Codex,
    Ollama,
    Compatible,
    Openai,
    Claude,
    Anthropic,
    Gemini,
    Lmstudio,
}
pub const ALL: [Kind; 8] = [
    Kind::Codex,
    Kind::Ollama,
    Kind::Compatible,
    Kind::Openai,
    Kind::Claude,
    Kind::Anthropic,
    Kind::Gemini,
    Kind::Lmstudio,
];
impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Ollama => "ollama",
            Self::Compatible => "compatible",
            Self::Openai => "openai",
            Self::Claude => "claude",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::Lmstudio => "lmstudio",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Codex => "Codex CLI",
            Self::Ollama => "Ollama",
            Self::Compatible => "OpenAI Compatible",
            Self::Openai => "OpenAI API",
            Self::Claude => "Claude Code",
            Self::Anthropic => "Anthropic API",
            Self::Gemini => "Gemini API",
            Self::Lmstudio => "LM Studio",
        }
    }
    pub fn cli(self) -> bool {
        matches!(self, Self::Codex | Self::Claude)
    }
    pub fn needs_key(self) -> bool {
        matches!(self, Self::Openai | Self::Anthropic | Self::Gemini)
    }
}
impl std::str::FromStr for Kind {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        let id = match s {
            "openai-compatible" => "compatible",
            "lm-studio" => "lmstudio",
            other => other,
        };
        ALL.into_iter()
            .find(|k| k.id() == id)
            .context("Unknown provider. Run cap ai providers")
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub provider: Kind,
    pub enabled: bool,
    pub model: String,
    pub endpoint: Option<String>,
    pub local_only: bool,
    pub stream: bool,
    pub max_output: u32,
    pub timeout: u64,
    pub context_limit: usize,
    pub max_requests: u32,
    pub max_retries: u32,
    pub session_budget: u64,
    pub input_rate: Option<f64>,
    pub output_rate: Option<f64>,
    pub use_key: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            provider: Kind::Codex,
            enabled: false,
            model: String::new(),
            endpoint: None,
            local_only: false,
            stream: false,
            max_output: 2048,
            timeout: 90,
            context_limit: 6000,
            max_requests: 12,
            max_retries: 0,
            session_budget: 120000,
            input_rate: None,
            output_rate: None,
            use_key: false,
        }
    }
}
impl Config {
    pub fn read(dir: &Path) -> Result<Self> {
        let path = dir.join("settings.json");
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        ensure!(
            std::fs::symlink_metadata(&path)?.is_file(),
            "Unsafe settings path"
        );
        serde_json::from_slice(&std::fs::read(path)?)
            .context("Invalid AI settings. Check settings.json")
    }
    pub fn save(&self, dir: &Path) -> Result<()> {
        self.validate()?;
        std::fs::create_dir_all(dir)?;
        let tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&tmp, self)?;
        tmp.as_file().sync_all()?;
        tmp.persist(dir.join("settings.json"))?;
        Ok(())
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=600).contains(&self.timeout)
                && (256..=100000).contains(&self.context_limit)
                && (128..=32768).contains(&self.max_output),
            "Choose timeout 1–600 seconds, context 256–100000 and output 128–32768 tokens"
        );
        ensure!(
            (1..=100).contains(&self.max_requests)
                && self.max_retries <= 3
                && (512..=10000000).contains(&self.session_budget),
            "Choose 1–100 requests, 0–3 retries and 512–10000000 session tokens"
        );
        ensure!(
            [self.input_rate, self.output_rate]
                .into_iter()
                .flatten()
                .all(|n| n.is_finite() && n >= 0.)
                && (!self.provider.cli()
                    || self.input_rate.is_none() && self.output_rate.is_none()),
            "Prices must be nonnegative and are available for API providers only"
        );
        let redactor = capsule_context::Redactor::new(&[]);
        ensure!(
            self.endpoint
                .as_ref()
                .is_none_or(|url| redactor.clean(url) == *url),
            "Remove credentials from the endpoint"
        );
        ensure!(
            self.model.len() <= 160
                && redactor.clean(&self.model) == self.model
                && !self.model.starts_with('-')
                && self
                    .model
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-:/".contains(&b)),
            "Invalid model identifier"
        );
        ensure!(
            !self.local_only || providers::local(self),
            "Local-only mode requires an approved local provider and loopback endpoint"
        );
        ensure!(
            !self.use_key || !self.provider.cli(),
            "CLI providers manage their own login"
        );
        providers::validate(self)
    }
    fn vault(&self) -> Result<keyring::Entry> {
        let id = format!(
            "{}-{:x}",
            self.provider.id(),
            Sha256::digest(self.endpoint.as_deref().unwrap_or_default())
        );
        keyring::Entry::new("Capsule Intelligence", &id)
            .map_err(|_| anyhow::anyhow!("OS credential store unavailable"))
    }
    pub fn store_key(&self, value: &str) -> Result<()> {
        self.validate()?;
        ensure!(
            !value.trim().is_empty() && !value.contains(['\n', '\r']),
            "Enter a valid API key"
        );
        self.vault()?
            .set_password(value)
            .map_err(|_| anyhow::anyhow!("Cannot save API key. Unlock the OS credential store"))
    }
    pub fn key(&self) -> Result<Option<String>> {
        if self.use_key || self.provider.needs_key() {
            match self.vault()?.get_password() {
                Ok(s) => Ok(Some(s)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(_) => bail!("Cannot access API credentials. Unlock the OS credential store"),
            }
        } else {
            Ok(None)
        }
    }
}
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct Usage {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cached: Option<u64>,
    pub total: Option<u64>,
}
#[derive(Debug)]
pub struct Reply {
    pub text: String,
    pub usage: Usage,
    pub model: Option<String>,
}
#[derive(Debug, Serialize)]
pub struct Status {
    pub available: bool,
    pub authenticated: Option<bool>,
    pub detail: String,
}

pub async fn bounded<T>(
    seconds: u64,
    work: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    tokio::select! {
    signal=tokio::signal::ctrl_c()=>{signal?;bail!("Interrupted by Ctrl+C")},
    r=tokio::time::timeout(Duration::from_secs(seconds),work)=>r.context("AI provider timed out. Check availability or increase the timeout")?
    }
}
