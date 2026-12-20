//! Only the adapters below know wire formats, command-line flags and authentication headers.
mod cli;
mod http;
mod response;

use crate::{Config, Kind, Reply, Status};
use anyhow::{Context, Result, bail, ensure};
use reqwest::Url;
use serde_json::Value;

type Delta<'a> = &'a (dyn Fn(&str) + Sync);
const MAX_RESPONSE: usize = 4 * 1024 * 1024;

fn endpoint(c: &Config) -> Result<Url> {
    let source = match (c.provider, c.endpoint.as_deref()) {
        (Kind::Ollama, None) => "http://127.0.0.1:11434",
        (Kind::Lmstudio, None) => "http://127.0.0.1:1234/v1",
        (Kind::Ollama | Kind::Lmstudio | Kind::Compatible, Some(s)) => s,
        (Kind::Compatible, None) => {
            bail!("Set the compatible provider's API base URL, including its version path")
        }
        (_, Some(_)) => bail!("This provider does not accept a custom endpoint"),
        (Kind::Openai, None) => "https://api.openai.com/v1",
        (Kind::Anthropic, None) => "https://api.anthropic.com/v1",
        (Kind::Gemini, None) => "https://generativelanguage.googleapis.com/v1beta",
        _ => bail!("This provider has no HTTP endpoint"),
    };
    ensure!(
        source.len() <= 512
            && !source.contains(['@', '\\', '?', '#', '%'])
            && !source.contains(char::is_whitespace),
        "Use an API base URL without secrets, user information, query parameters or fragments"
    );
    let mut url = Url::parse(source).context("Invalid AI API base URL")?;
    ensure!(
        url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Expected an API base URL without credentials"
    );
    // Never ask the system resolver to decide where local requests go.
    if url.host_str() == Some("localhost") {
        url.set_host(Some("127.0.0.1"))?;
    }
    let loopback = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    ensure!(
        url.scheme() == "https" || (loopback && url.scheme() == "http"),
        "Use HTTPS for remote providers"
    );
    if matches!(c.provider, Kind::Ollama | Kind::Lmstudio) {
        ensure!(loopback, "Use a loopback address for Ollama or LM Studio");
    }
    if c.provider == Kind::Ollama {
        ensure!(
            url.path() == "/",
            "Set the Ollama base URL without an API path"
        );
    }
    Ok(url)
}

pub fn local(c: &Config) -> bool {
    matches!(c.provider, Kind::Ollama | Kind::Lmstudio) && endpoint(c).is_ok()
}

pub fn validate(c: &Config) -> Result<()> {
    ensure!(
        !c.local_only || local(c),
        "Only a local Ollama or LM Studio server is allowed in local-only mode"
    );
    if c.provider.cli() {
        ensure!(
            c.endpoint.is_none(),
            "CLI providers manage their own endpoints"
        );
    } else {
        endpoint(c)?;
    }
    ensure!(
        !c.model.starts_with('-')
            && !c.model.contains("..")
            && c.model.len() <= 160
            && c.model
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_:./".contains(&b)),
        "Invalid model ID"
    );
    if c.provider == Kind::Ollama {
        ensure!(
            !c.model.to_ascii_lowercase().contains("cloud"),
            "Choose a locally installed Ollama model. Cloud routing is disabled"
        );
    }
    if c.provider == Kind::Gemini {
        ensure!(
            !c.model.contains(['/', ':']),
            "Use the Gemini model ID without the models/ prefix"
        );
    }
    Ok(())
}

pub async fn status(c: &Config, key: Option<&str>) -> Result<Status> {
    validate(c)?;
    if c.provider.cli() {
        return cli::status(c.provider).await;
    }
    if (c.provider.needs_key() || c.use_key) && key.is_none() {
        return Ok(Status {
            available: false,
            authenticated: Some(false),
            detail: "Missing API key. Run cap ai setup".into(),
        });
    }
    let list = http::models(c, key).await?;
    let found = c.model.is_empty() || list.contains(&c.model);
    let detail = if list.is_empty() {
        "Connected, no models available".into()
    } else if !found {
        "Connected, configured model not listed".into()
    } else {
        format!("Connected, {} models listed", list.len())
    };
    Ok(Status {
        available: !list.is_empty() && found,
        authenticated: key.map(|_| true),
        detail,
    })
}

pub async fn models(c: &Config, key: Option<&str>) -> Result<Vec<String>> {
    validate(c)?;
    if c.provider.cli() {
        let status = cli::status(c.provider).await?;
        ensure!(status.available, "{}", status.detail);
        // The supported CLI versions expose no model catalog command.
        return Ok(Vec::new());
    }
    http::models(c, key).await
}

pub async fn generate(
    c: &Config,
    key: Option<&str>,
    prompt: &str,
    schema: &Value,
    on_delta: Delta<'_>,
) -> Result<Reply> {
    validate(c)?;
    if c.provider.cli() {
        return cli::generate(c, prompt, schema, on_delta).await;
    }
    ensure!(
        !c.model.is_empty(),
        "Choose a model with cap ai models and cap ai setup"
    );
    http::generate(c, key, prompt, schema, on_delta).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loopback_is_literal_and_never_redirects_to_cloud() -> Result<()> {
        let mut c = Config {
            provider: Kind::Ollama,
            local_only: true,
            ..Config::default()
        };
        for url in ["http://localhost:11434", "http://[::1]:11434"] {
            c.endpoint = Some(url.into());
            validate(&c)?;
            assert!(!endpoint(&c)?.as_str().contains("localhost"));
        }
        for url in [
            "http://localhost.attacker.test",
            "https://127.0.0.1@attacker.test",
            "http://127.0.0.1:80/subpath",
            "http://127.0.0.1?key=value",
            "http://192.168.1.1",
            "https://ollama.com",
        ] {
            c.endpoint = Some(url.into());
            assert!(validate(&c).is_err());
        }
        c.endpoint = None;
        for model in ["remote:cloud", "remote-cloud", "name:Cloud"] {
            c.model = model.into();
            assert!(validate(&c).is_err());
        }
        c.model.clear();
        for provider in [
            Kind::Codex,
            Kind::Claude,
            Kind::Openai,
            Kind::Gemini,
            Kind::Anthropic,
            Kind::Compatible,
        ] {
            c.provider = provider;
            assert!(validate(&c).is_err());
        }
        Ok(())
    }

    #[tokio::test]
    async fn missing_credentials_never_issue_a_request() -> Result<()> {
        for provider in [Kind::Openai, Kind::Anthropic, Kind::Gemini] {
            let c = Config {
                provider,
                ..Config::default()
            };
            assert_eq!(status(&c, None).await?.authenticated, Some(false));
            assert!(models(&c, None).await.is_err());
        }
        Ok(())
    }
}
