use super::*;
use serde_json::Value;
use std::time::Instant;

pub trait Provider {
    fn request(
        &self,
        config: &Config,
        key: Option<&str>,
        prompt: &str,
        schema: &Value,
        delta: &(dyn Fn(&str) + Sync),
    ) -> impl std::future::Future<Output = Result<Reply>>;
}
pub struct Transport;
impl Provider for Transport {
    async fn request(
        &self,
        c: &Config,
        k: Option<&str>,
        prompt: &str,
        schema: &Value,
        delta: &(dyn Fn(&str) + Sync),
    ) -> Result<Reply> {
        providers::generate(c, k, prompt, schema, delta).await
    }
}

#[derive(Default)]
pub struct Session {
    pub requests: u32,
    pub spent: u64,
}
impl Session {
    fn reserve(&mut self, c: &Config, estimate: u64) -> Result<()> {
        ensure!(
            self.requests < c.max_requests,
            "AI request budget exhausted"
        );
        ensure!(
            self.spent.saturating_add(estimate) <= c.session_budget,
            "AI session token budget exhausted"
        );
        self.requests += 1;
        self.spent += estimate;
        Ok(())
    }
    pub async fn send(
        &mut self,
        provider: &impl Provider,
        request: Request<'_>,
        validate: impl Fn(&str) -> Result<()>,
    ) -> Result<Reply> {
        let Request {
            config: c,
            project,
            prompt,
            schema,
            ledger,
            delta,
        } = request;
        ensure!(
            c.enabled,
            "AI is disabled. Run cap ai setup or select --provider"
        );
        c.validate()?;
        let key = c.key()?;
        ensure!(
            !c.provider.needs_key() || key.is_some(),
            "API credentials missing. Run cap ai setup"
        );
        let estimate =
            (prompt.len() + schema.to_string().len()).div_ceil(3) as u64 + u64::from(c.max_output);
        for attempt in 0..=c.max_retries {
            self.reserve(c, estimate)?;
            let start = Instant::now();
            let mut result = bounded(
                c.timeout,
                provider.request(c, key.as_deref(), prompt, schema, delta),
            )
            .await;
            if let Ok(r) = &mut result {
                if let Some(token) = &key {
                    r.text = r.text.replace(token, "<redacted>");
                    if r.model.as_ref().is_some_and(|s| s.contains(token)) {
                        r.model = None
                    }
                }
                if let Some(total) = r.usage.total {
                    self.spent = self.spent.saturating_sub(estimate).saturating_add(total)
                }
            }
            let valid = result
                .as_ref()
                .ok()
                .map(|r| -> Result<()> {
                    ensure!(self.spent <= c.session_budget, "AI token budget exceeded");
                    ensure!(
                        r.text.len() <= c.max_output as usize * 8
                            && r.usage.output.is_none_or(|n| n <= u64::from(c.max_output)),
                        "AI response exceeded output budget"
                    );
                    validate(&r.text)
                })
                .transpose();
            ledger.record(
                c,
                project,
                start.elapsed().as_millis() as u64,
                result.is_ok() && valid.is_ok(),
                result.as_ref().ok(),
            )?;
            valid?;
            match result {
                Ok(r) => return Ok(r),
                Err(e)
                    if attempt < c.max_retries
                        && (e.to_string().contains("temporarily unavailable")
                            || e.to_string().contains("timed out")) =>
                {
                    bounded(6, async {
                        tokio::time::sleep(Duration::from_millis(250 << attempt)).await;
                        Ok(())
                    })
                    .await?;
                }
                Err(e) => return Err(e),
            }
        }
        bail!("AI retry limit reached")
    }
}
pub struct Request<'a> {
    pub config: &'a Config,
    pub project: &'a str,
    pub prompt: &'a str,
    pub schema: &'a Value,
    pub ledger: &'a Ledger,
    pub delta: &'a (dyn Fn(&str) + Sync),
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Mock;
    impl Provider for Mock {
        async fn request(
            &self,
            _: &Config,
            _: Option<&str>,
            prompt: &str,
            _: &Value,
            _: &(dyn Fn(&str) + Sync),
        ) -> Result<Reply> {
            if prompt == "wait" {
                std::future::pending::<()>().await
            }
            Ok(Reply {
                text: prompt.to_owned(),
                usage: Usage::default(),
                model: None,
            })
        }
    }
    #[tokio::test]
    async fn malformed_and_over_budget_are_rejected() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Ledger::open(dir.path())?;
        let c = Config {
            enabled: true,
            max_requests: 1,
            ..Default::default()
        };
        let mut s = Session::default();
        let request = || Request {
            config: &c,
            project: "qa",
            prompt: "not json",
            schema: &Value::Null,
            ledger: &db,
            delta: &|_| {},
        };
        assert!(
            s.send(&Mock, request(), |s| Ok(
                serde_json::from_str::<Value>(s).map(|_| ())?
            ))
            .await
            .is_err()
        );
        assert!(s.send(&Mock, request(), |_| Ok(())).await.is_err());
        assert_eq!(db.usage()?[0]["failed"], 1);
        assert!(
            Session::default()
                .reserve(&c, c.session_budget + 1)
                .is_err()
        );
        Ok(())
    }
    #[tokio::test]
    async fn timeout_and_cancellation_drop_the_request() {
        let c = Config::default();
        let work = || Mock.request(&c, None, "wait", &Value::Null, &|_| {});
        assert!(bounded(0, work()).await.is_err());
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let _ = tx.send(());
        tokio::select! { _=rx=>(), _=bounded(10,work())=>panic!("pending provider completed") };
    }
}
