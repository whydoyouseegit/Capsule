use super::{Delta, endpoint, response};
use crate::{Config, Kind, Reply};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, RequestBuilder, Response, header::HeaderValue};
use serde_json::{Value, json};
use std::time::Duration;

struct Api<'a> {
    cfg: &'a Config,
    base: String,
    client: Client,
    key: Option<&'a str>,
}
impl<'a> Api<'a> {
    fn new(cfg: &'a Config, key: Option<&'a str>) -> Result<Self> {
        ensure!(
            !(cfg.provider.needs_key() || cfg.use_key) || key.is_some_and(|s| !s.trim().is_empty()),
            "Missing API key. Run cap ai setup"
        );
        let base = endpoint(cfg)?.as_str().trim_end_matches('/').to_owned();
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(cfg.timeout.min(10)))
            .timeout(Duration::from_secs(cfg.timeout))
            .build()
            .context("Cannot initialize the provider HTTP client")?;
        Ok(Self {
            cfg,
            client,
            base,
            key,
        })
    }

    fn request(&self, path: &str, payload: Option<&Value>) -> Result<RequestBuilder> {
        let url = format!("{}{path}", self.base);
        let mut req = if let Some(v) = payload {
            self.client.post(url).json(v)
        } else {
            self.client.get(url)
        };
        if self.cfg.provider == Kind::Anthropic {
            req = req.header("anthropic-version", "2026-10-21");
        }
        if let Some(key) = self.key {
            let (field, value) = match self.cfg.provider {
                Kind::Gemini => ("x-goog-api-key", key.to_string()),
                Kind::Anthropic => ("x-api-key", key.to_string()),
                _ => ("authorization", format!("Bearer {key}")),
            };
            let mut secret =
                HeaderValue::from_str(&value).context("The API key is not a valid header value")?;
            secret.set_sensitive(true);
            req = req.header(field, secret);
        }
        Ok(req)
    }

    async fn call(&self, path: &str, payload: Option<&Value>) -> Result<Response> {
        let res = self.request(path, payload)?.send().await.map_err(|e| {
            // reqwest errors may contain the full URL. Never replay raw response bodies.
            let cause = if e.is_timeout() {
                "request timed out"
            } else if e.is_connect() {
                "cannot connect. Check the endpoint, TLS and provider availability"
            } else {
                "invalid or interrupted request"
            };
            anyhow::anyhow!("{} {cause}", self.cfg.provider.title())
        })?;
        let code = res.status();
        if !code.is_success() {
            let advice = match code.as_u16() {
                300..=399 => "Redirect refused. Configure the final endpoint directly",
                401 | 403 => "Authentication failed. Check your API key and provider access",
                429 => "Rate or usage limit reached. Check the account quota",
                502..=504 => "Server temporarily unavailable. Retry later",
                404 => "Check the API base URL and model identifier",
                400 | 422 => "Check model support for JSON Schema, streaming and the output limit",
                _ => "Check the service and request limits",
            };
            bail!(
                "{} HTTP {}. {advice}",
                self.cfg.provider.title(),
                code.as_u16()
            );
        }
        Ok(res)
    }
}

pub(super) fn remote(v: &Value) -> bool {
    ["remote_model", "remote_host"]
        .iter()
        .any(|key| !v[key].is_null() && v[key] != "")
}

pub(super) async fn models(c: &Config, key: Option<&str>) -> Result<Vec<String>> {
    let api = Api::new(c, key)?;
    let path = match c.provider {
        Kind::Ollama => "/api/tags",
        Kind::Gemini => "/models?pageSize=1000",
        _ => "/models",
    };
    let result = response::json(api.call(path, None).await?).await?;
    let field = if matches!(c.provider, Kind::Ollama | Kind::Gemini) {
        "models"
    } else {
        "data"
    };
    let mut ids = Vec::new();
    for row in result[field]
        .as_array()
        .context("Invalid model listing response")?
    {
        let id = match c.provider {
            Kind::Ollama if remote(row) => continue,
            Kind::Ollama => row["name"].as_str(),
            Kind::Gemini => {
                if row["supportedGenerationMethods"]
                    .as_array()
                    .is_some_and(|a| !a.iter().any(|m| m == "generateContent"))
                {
                    continue;
                }
                row["name"].as_str().and_then(|s| s.strip_prefix("models/"))
            }
            _ => row["id"].as_str(),
        };
        if let Some(id) = id.filter(|s| {
            !s.is_empty()
                && s.len() <= 160
                && !key.is_some_and(|k| s.contains(k))
                && !s.starts_with('-')
                && !s.contains("..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-:/".contains(&b))
        }) && !(c.provider == Kind::Ollama && id.to_ascii_lowercase().contains("cloud"))
        {
            ids.push(id.to_string());
        }
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

fn payload(c: &Config, prompt: &str, schema: &Value) -> Result<(String, Value)> {
    let messages = json!([{"role":"user","content":prompt}]);
    Ok(match c.provider {
        Kind::Ollama => (
            "/api/chat".into(),
            json!({
                "model":c.model,"messages":messages,"stream":c.stream,
                "format":schema,"options":{"num_predict":c.max_output,"temperature":0}
            }),
        ),
        Kind::Gemini => {
            let action = if c.stream {
                "streamGenerateContent?alt=sse"
            } else {
                "generateContent"
            };
            (
                format!("/models/{}:{action}", c.model),
                json!({
                    "contents":[{"role":"user","parts":[{"text":prompt}]}],
                    "generationConfig":{"responseMimeType":"application/json","responseJsonSchema":schema,"maxOutputTokens":c.max_output}
                }),
            )
        }
        Kind::Anthropic => (
            "/messages".into(),
            json!({
                "model":c.model,"messages":messages,"stream":c.stream,"max_tokens":c.max_output,
                "output_config":{"format":{"type":"json_schema","schema":schema}}
            }),
        ),
        Kind::Openai | Kind::Compatible | Kind::Lmstudio => {
            let mut data = json!({
                "model":c.model,"messages":messages,"stream":c.stream,
                "response_format":{"type":"json_schema","json_schema":{"name":"capsule_proposal","strict":true,"schema":schema}}
            });
            if c.provider == Kind::Openai {
                data["max_completion_tokens"] = json!(c.max_output);
                data["store"] = json!(false);
                if c.stream {
                    data["stream_options"] = json!({"include_usage":true});
                }
            } else {
                data["max_tokens"] = json!(c.max_output);
            }
            ("/chat/completions".into(), data)
        }
        _ => bail!("This CLI does not use HTTP"),
    })
}

pub(super) async fn generate(
    c: &Config,
    key: Option<&str>,
    prompt: &str,
    schema: &Value,
    on_delta: Delta<'_>,
) -> Result<Reply> {
    let api = Api::new(c, key)?;
    if c.provider == Kind::Ollama {
        // A local Ollama server can route an alias to the cloud. Require evidence of local weights.
        let info = response::json(
            api.call("/api/show", Some(&json!({"model":c.model})))
                .await?,
        )
        .await?;
        ensure!(
            !remote(&info)
                && info["model_info"]
                    .as_object()
                    .is_some_and(|m| !m.is_empty()),
            "Cannot verify a local Ollama model. Choose installed local weights without a remote alias"
        );
    }
    let (path, body) = payload(c, prompt, schema)?;
    let response = api.call(&path, Some(&body)).await?;
    response::read(c, response, on_delta).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[test]
    fn authentication_is_header_only() -> Result<()> {
        for provider in [Kind::Anthropic, Kind::Gemini, Kind::Openai] {
            let c = Config {
                provider,
                model: "test".into(),
                ..Config::default()
            };
            let api = Api::new(&c, Some("secret-value"))?;
            let (path, body) = payload(&c, "question", &json!({"type":"object"}))?;
            let req = api.request(&path, Some(&body))?.build()?;
            assert!(!req.url().as_str().contains("secret-value"));
            assert!(!body.to_string().contains("secret-value"));
            let field = match provider {
                Kind::Gemini => "x-goog-api-key",
                Kind::Anthropic => "x-api-key",
                _ => "authorization",
            };
            assert!(req.headers()[field].is_sensitive());
            assert!(!format!("{:?}", req.headers()).contains("secret-value"));
        }
        Ok(())
    }

    async fn server(first: String) -> Result<(Config, tokio::task::JoinHandle<Result<()>>)> {
        let socket = TcpListener::bind("127.0.0.1:0").await?;
        let cfg = Config {
            provider: Kind::Ollama,
            model: "test".into(),
            endpoint: Some(format!("http://{}", socket.local_addr()?)),
            local_only: true,
            timeout: 2,
            ..Config::default()
        };
        let task = tokio::spawn(async move {
            let (mut client, _) = socket.accept().await?;
            let mut buf = [0u8; 4096];
            let n = client.read(&mut buf).await?;
            ensure!(
                !String::from_utf8_lossy(&buf[..n]).contains("private prompt"),
                "Prompt sent before model verification"
            );
            client.write_all(first.as_bytes()).await?;
            client.shutdown().await?;
            ensure!(
                tokio::time::timeout(Duration::from_millis(250), socket.accept())
                    .await
                    .is_err(),
                "A second request was attempted"
            );
            Ok(())
        });
        Ok((cfg, task))
    }

    #[tokio::test]
    async fn refuses_redirects_and_remote_model_aliases_before_prompts() -> Result<()> {
        let body = r#"{"remote_model":"id","model_info":{"capability":1}}"#;
        for data in [
            format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()),
            "HTTP/1.1 307 Temporary Redirect\r\nConnection: close\r\nLocation: /api/chat\r\nContent-Length: 0\r\n\r\n".into()
        ] {
            let (cfg,task)=server(data).await?;
            assert!(generate(&cfg,None,"private prompt",&json!({}),&|_|{}).await.is_err());
            task.await??;
        }
        Ok(())
    }

    #[tokio::test]
    async fn authentication_failure_hides_the_response_body() -> Result<()> {
        let (cfg,task)=server("HTTP/1.1 401 Unauthorized\r\nConnection: close\r\nContent-Length: 12\r\n\r\nsecret-value".into()).await?;
        let err = models(&cfg, Some("secret-value"))
            .await
            .err()
            .context("Expected authentication failure")?;
        let detail = format!("{err:#}");
        assert!(detail.contains("401") && !detail.contains("secret-value"));
        task.await??;
        Ok(())
    }

    #[tokio::test]
    async fn unresponsive_local_provider_is_bounded() -> Result<()> {
        let socket = TcpListener::bind("127.0.0.1:0").await?;
        let cfg = Config {
            provider: Kind::Ollama,
            local_only: true,
            endpoint: Some(format!("http://{}", socket.local_addr()?)),
            timeout: 1,
            ..Config::default()
        };
        // A listening TCP socket accepts the handshake but never sends an HTTP reply.
        let r = tokio::time::timeout(Duration::from_secs(5), models(&cfg, None)).await?;
        assert!(r.is_err_and(|e| e.to_string().contains("timed out")));
        Ok(())
    }
}
