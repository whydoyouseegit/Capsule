use super::{Delta, MAX_RESPONSE};
use crate::{Config, Kind, Reply, Usage};
use anyhow::{Result, bail, ensure};
use reqwest::Response;
use serde_json::Value;

pub(super) fn usage(kind: Kind, v: &Value) -> Result<Usage> {
    let mut u = Usage::default();
    match kind {
        Kind::Codex | Kind::Anthropic | Kind::Claude => {
            u.input = v["input_tokens"].as_u64();
            u.output = v["output_tokens"].as_u64();
            u.cached = if kind == Kind::Codex {
                v["cached_input_tokens"].as_u64()
            } else {
                v["cache_read_input_tokens"].as_u64()
            };
            // Claude reports uncached input and cache reads/writes separately.
            if kind != Kind::Codex {
                for extra in [u.cached, v["cache_creation_input_tokens"].as_u64()]
                    .into_iter()
                    .flatten()
                {
                    u.input = u.input.and_then(|n| n.checked_add(extra));
                }
            }
        }
        Kind::Ollama => {
            u.input = v["prompt_eval_count"].as_u64();
            u.output = v["eval_count"].as_u64();
        }
        Kind::Gemini => {
            u.input = v["promptTokenCount"].as_u64();
            u.output = v["candidatesTokenCount"].as_u64();
            u.cached = v["cachedContentTokenCount"].as_u64();
            u.total = v["totalTokenCount"].as_u64();
        }
        _ => {
            u.input = v["prompt_tokens"].as_u64();
            u.output = v["completion_tokens"].as_u64();
            u.total = v["total_tokens"].as_u64();
            u.cached = v["prompt_tokens_details"]["cached_tokens"].as_u64();
        }
    }
    complete(u)
}
fn complete(mut u: Usage) -> Result<Usage> {
    if u.total.is_none()
        && let (Some(i), Some(o)) = (u.input, u.output)
    {
        u.total = i.checked_add(o);
    }
    ensure!(
        [u.input, u.output, u.cached, u.total]
            .into_iter()
            .flatten()
            .all(|n| n <= 1_000_000_000),
        "Invalid provider usage counts"
    );
    Ok(u)
}

fn parse(raw: &[u8]) -> Result<Value> {
    serde_json::from_slice(raw).map_err(|_| anyhow::anyhow!("AI provider returned malformed JSON"))
}

pub(super) async fn json(mut response: Response) -> Result<Value> {
    let mut buf = Vec::new();
    while let Some(bytes) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("AI response was interrupted"))?
    {
        ensure!(
            buf.len() + bytes.len() <= MAX_RESPONSE,
            "AI response size limit exceeded"
        );
        buf.extend_from_slice(&bytes);
    }
    parse(&buf)
}

struct Decoder<'a> {
    reply: Reply,
    kind: Kind,
    delta: Delta<'a>,
    streaming: bool,
    done: bool,
}

impl<'a> Decoder<'a> {
    fn new(c: &Config, delta: Delta<'a>) -> Self {
        Self {
            kind: c.provider,
            delta,
            streaming: c.stream,
            done: false,
            reply: Reply {
                text: String::new(),
                model: None,
                usage: Usage::default(),
            },
        }
    }
    fn push(&mut self, chunk: &Value) {
        if let Some(s) = chunk.as_str().filter(|s| !s.is_empty()) {
            self.reply.text.push_str(s);
            if self.streaming {
                (self.delta)(s);
            }
        }
    }
    fn frame(&mut self, v: Value) -> Result<()> {
        ensure!(
            v.is_object() && v["error"].is_null() && v["type"] != "error",
            "The AI server rejected the request. Check model and schema support"
        );
        if let Some(s) = v["model"].as_str().or(v["modelVersion"].as_str())
            && s.len() <= 160
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_:./".contains(&b))
        {
            self.reply.model = Some(s.into());
        }
        match self.kind {
            Kind::Ollama => {
                ensure!(
                    !super::http::remote(&v),
                    "Remote Ollama models are disabled"
                );
                self.push(&v["message"]["content"]);
                if v["done"] == true {
                    ensure!(
                        v["done_reason"] != "length",
                        "Ollama reached its output limit"
                    );
                    self.reply.usage = usage(self.kind, &v)?;
                    self.done = true;
                }
            }
            Kind::Gemini => {
                if let Some(parts) = v["candidates"][0]["content"]["parts"].as_array() {
                    for p in parts.iter().filter(|p| p["thought"] != true) {
                        self.push(&p["text"]);
                    }
                }
                if let Some(reason) = v["candidates"][0]["finishReason"].as_str() {
                    ensure!(reason == "STOP", "Gemini output blocked or truncated");
                    self.done = true;
                }
                if v["usageMetadata"].is_object() {
                    self.reply.usage = usage(self.kind, &v["usageMetadata"])?
                }
            }
            Kind::Anthropic => match v["type"].as_str() {
                Some("message") => {
                    ensure!(
                        v["stop_reason"] == "end_turn",
                        "Anthropic returned incomplete output"
                    );
                    if let Some(content) = v["content"].as_array() {
                        for p in content.iter().filter(|p| p["type"] == "text") {
                            self.push(&p["text"])
                        }
                    }
                    self.reply.usage = usage(self.kind, &v["usage"])?;
                    self.done = true;
                }
                Some("message_start") => {
                    self.reply.usage = usage(self.kind, &v["message"]["usage"])?
                }
                Some("content_block_delta") if v["delta"]["type"] == "text_delta" => {
                    self.push(&v["delta"]["text"])
                }
                Some("message_delta") => {
                    if let Some(reason) = v["delta"]["stop_reason"].as_str() {
                        ensure!(reason == "end_turn", "Anthropic stream ended early");
                    }
                    let u = usage(self.kind, &v["usage"])?;
                    let prev = &mut self.reply.usage;
                    prev.output = u.output.or(prev.output);
                    prev.total = None;
                }
                Some("message_stop") => self.done = true,
                _ => {}
            },
            _ => {
                let choice = &v["choices"][0];
                if let Some(reason) = choice["finish_reason"].as_str() {
                    ensure!(reason == "stop", "Completion blocked or truncated");
                    self.done = true;
                }
                self.push(&choice[if self.streaming { "delta" } else { "message" }]["content"]);
                if v["usage"].is_object() {
                    self.reply.usage = usage(self.kind, &v["usage"])?
                }
            }
        }
        Ok(())
    }

    fn line(&mut self, raw: &[u8]) -> Result<()> {
        let raw = raw.trim_ascii();
        if raw.is_empty() {
            return Ok(());
        }
        let data = if self.kind == Kind::Ollama {
            raw
        } else if let Some(data) = raw.strip_prefix(b"data:") {
            data.trim_ascii()
        } else if raw.starts_with(b":")
            || raw.starts_with(b"event:")
            || raw.starts_with(b"id:")
            || raw.starts_with(b"retry:")
        {
            return Ok(());
        } else {
            bail!("Expected a stream of server-sent events")
        };
        if data == b"[DONE]" {
            self.done = true;
            return Ok(());
        }
        self.frame(parse(data)?)
    }
    fn finish(mut self) -> Result<Reply> {
        ensure!(
            self.done && !self.reply.text.trim().is_empty(),
            "No complete AI message received. Check model and streaming support"
        );
        self.reply.usage = complete(self.reply.usage)?;
        Ok(self.reply)
    }
}

pub(super) async fn read(c: &Config, mut response: Response, on_delta: Delta<'_>) -> Result<Reply> {
    let mut decoder = Decoder::new(c, on_delta);
    if !c.stream {
        decoder.frame(json(response).await?)?;
        return decoder.finish();
    }
    let mut pending = Vec::new();
    let mut total = 0;
    while let Some(bytes) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!("AI stream interrupted"))?
    {
        total += bytes.len();
        ensure!(total <= MAX_RESPONSE, "AI response size limit exceeded");
        // Preserve split UTF-8 code points and JSON tokens until a complete line arrives.
        for segment in bytes.split_inclusive(|b| *b == b'\n') {
            pending.extend_from_slice(segment);
            if segment.ends_with(b"\n") {
                decoder.line(&pending)?;
                pending.clear();
            }
        }
    }
    decoder.line(&pending)?;
    decoder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    #[test]
    fn streamed_usage_and_hidden_reasoning() -> Result<()> {
        let seen = Mutex::new(String::new());
        let delta = |s: &str| {
            if let Ok(mut text) = seen.lock() {
                text.push_str(s);
            }
        };
        let mut d = Decoder::new(
            &Config {
                provider: Kind::Openai,
                stream: true,
                ..Config::default()
            },
            &delta,
        );
        d.line(br#"data: {"choices":[{"delta":{"reasoning":"private","content":"{"}}]}"#)?;
        d.line(br#"data: {"choices":[{"delta":{"content":"}"},"finish_reason":"stop"}]}"#)?;
        d.line(br#"data: {"choices":[],"usage":{"prompt_tokens":12,"completion_tokens":9}}"#)?;
        d.line(b"data: [DONE]\r\n")?;
        assert_eq!(d.finish()?.usage.total, Some(21));
        assert_eq!(seen.into_inner().unwrap_or_default(), "{}");
        Ok(())
    }

    #[test]
    fn malformed_streams_never_produce_a_reply() -> Result<()> {
        let mut d = Decoder::new(
            &Config {
                provider: Kind::Ollama,
                stream: true,
                ..Config::default()
            },
            &|_| {},
        );
        d.line(br#"{"message":{"content":"{}"}}"#)?;
        assert!(d.line(b"invalid").is_err());
        assert!(d.finish().is_err());
        Ok(())
    }
}
