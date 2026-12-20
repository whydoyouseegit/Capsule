use super::{home_chat::Activity, reports, worker::home};
use anyhow::{Context, Result, bail, ensure};
use capsule_ai::{Config, Ledger, Session, providers};
use capsule_context::{Context as Bundle, Redactor};
use capsule_core::{
    source::Snapshot,
    store::{self, Store},
};
use capsule_detect::env::{Values, Variables};
use capsule_patches::{Engine as Patches, advice};
use capsule_runtime::Engine;
use capsule_security as policy;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, mpsc::SyncSender};
use tokio_util::sync::CancellationToken;

pub(super) enum Event {
    Loaded(Config, Vec<Value>),
    Models(Vec<String>),
    Preview(Box<Preview>),
    Answer(Turn),
    Cleared,
}
pub(super) struct Turn {
    pub question: String,
    pub answer: String,
    pub details: String,
    pub usage: String,
    pub patch: Option<(String, String)>,
}

pub(super) struct Preview {
    pub config: Config,
    pub ctx: Bundle,
    pub payload: String,
    pub edit: bool,
    pub peers: Vec<(String, String)>,
    pub fix: bool,
    pub activity: Activity,
    name: String,
    deployment: String,
    snapshot: Option<Snapshot>,
    redactor: Redactor,
}

pub(super) struct Query {
    pub config: Config,
    pub name: String,
    pub offline: bool,
    pub question: String,
    pub action: Option<usize>,
    pub recent: Vec<Value>,
    pub selected_logs: Option<String>,
    pub peers: Vec<String>,
    pub fix: bool,
    pub activity: Activity,
}

fn current(name: &str, id: &str) -> Result<()> {
    if name.is_empty() {
        return Ok(());
    }
    ensure!(
        match Store::open()?.lookup(name)? {
            Some(i) => i.deployment.id == id,
            None => reports::latest(name)?["diagnostics"]["operation"] == id,
        },
        "The instance changed. Review a new request"
    );
    Ok(())
}

pub(super) fn load(name: Option<&str>, history: bool) -> Result<Event> {
    let dir = home()?;
    let c = Config::read(&dir)?;
    c.validate()?;
    let mut turns = if history {
        Ledger::open(&dir)?.history(name)?
    } else {
        Vec::new()
    };
    let redactor = Redactor::new(&[]);
    for t in &mut turns {
        for field in ["instance", "question", "answer"] {
            t[field] = json!(redactor.clean(t[field].as_str().unwrap_or_default()));
        }
    }
    Ok(Event::Loaded(c, turns))
}

pub(super) async fn models(c: Config) -> Result<Event> {
    c.validate()?;
    let key = c.key()?;
    let list = capsule_ai::bounded(c.timeout, providers::models(&c, key.as_deref())).await?;
    ensure!(
        !list.is_empty(),
        "No models listed. Press M to enter a supported model ID"
    );
    Ok(Event::Models(list))
}

struct Project {
    name: String,
    deployment: String,
    metadata: Value,
    logs: String,
    snapshot: Option<Snapshot>,
}

// Keep distinct values for common keys (e.g. DATABASE_URL) across projects.
// The same redactor is applied to every excerpt and the returned answer.
#[derive(Default)]
struct Secrets {
    values: Values,
    variables: Variables,
}
impl Secrets {
    fn include(&mut self, values: Values, variables: &Variables) {
        for (k, v) in values {
            let id = format!("{}_{}", self.values.len(), k);
            if let Some(var) = variables.get(&k) {
                self.variables.insert(id.clone(), var.clone());
            }
            self.values.insert(id, v);
        }
    }
    fn redactor(&self) -> Redactor {
        advice::redact_variables(&self.values, &self.variables)
    }
}

impl Query {
    pub async fn prepare(self) -> Result<Event> {
        let Self {
            config,
            name,
            offline,
            question,
            action,
            recent,
            selected_logs,
            peers,
            fix,
            activity,
        } = self;
        ensure!(
            config.enabled,
            "AI is off. Choose a provider with P or run cap ai setup"
        );
        config.validate()?;
        ensure!(
            !offline || providers::local(&config),
            "Offline mode requires local inference"
        );
        ensure!(
            config.provider.cli() || !config.model.is_empty(),
            "Choose a model with M"
        );

        let home = home()?;
        let edit = action == Some(5) || fix;
        ensure!(
            !edit || (!name.is_empty() && peers.is_empty()),
            "Select one application for a patch"
        );
        let mut projects = Vec::new();
        let mut secrets = Secrets::default();
        for project in std::iter::once(name.clone()).chain(peers) {
            if project.is_empty() {
                projects.push(Project {
                    name: project,
                    deployment: String::new(),
                    metadata: json!({"recent_conversation": recent}),
                    logs: String::new(),
                    snapshot: None,
                });
            } else {
                activity.set("Reading project configuration");
                let mut p = project_input(
                    project,
                    &home,
                    action,
                    &activity,
                    &mut secrets,
                    selected_logs.clone().unwrap_or_default(),
                )
                .await?;
                if projects.is_empty() {
                    p.metadata["recent_conversation"] = json!(recent);
                }
                projects.push(p);
            }
        }
        let redactor = secrets.redactor();
        activity.set("Filtering project context");
        let ctx = collect(&projects, &home, &question, &redactor, config.context_limit)?;
        let payload = serde_json::to_string_pretty(&serde_json::from_str::<Value>(&ctx.text)?)?;
        let mut projects = projects.into_iter();
        let first = projects.next().context("No context selected")?;
        ensure!(
            !edit || first.snapshot.is_some(),
            "No local source snapshot for patch generation. Refresh the repository cache"
        );
        Ok(Event::Preview(Box::new(Preview {
            config,
            name,
            deployment: first.deployment,
            snapshot: first.snapshot,
            peers: projects.map(|p| (p.name, p.deployment)).collect(),
            redactor,
            ctx,
            payload,
            edit,
            fix,
            activity,
        })))
    }
}

async fn project_input(
    name: String,
    home: &std::path::Path,
    action: Option<usize>,
    activity: &Activity,
    secrets: &mut Secrets,
    mut logs: String,
) -> Result<Project> {
    let patches = Patches::new(home, &name)?;
    let (deployment, mut metadata, snapshot) = if let Some(i) = Store::open()?.lookup(&name)? {
        let d = &i.deployment;
        let mut metadata = json!({
            "name":i.name,"runtime":i.runtime,"framework":i.framework,"last_status":i.status,
            "environment":i.environment.keys().collect::<Vec<_>>(),
            "missing":i.environment.iter().filter(|(k,v)|v.required&&!i.keys.contains(k)).map(|(k,_)|k).collect::<Vec<_>>(),
            "ports":{"internal":d.internal_port,"loopback":d.external_port},
            "services":d.services.iter().map(|s|json!({"service":s.spec.kind,"version":s.spec.version,"internal_port":s.spec.kind.provider().port})).collect::<Vec<_>>(),
            "docker":"Unavailable",
        });
        activity.set("Inspecting service status");
        let mut values = None;
        if let Ok(engine) = Engine::connect().await {
            values = engine.values(d, &i.keys).await.ok();
            if let Ok(status) = engine.diagnostics(d).await {
                metadata["docker"] = status;
            }
            if logs.is_empty() && matches!(action, Some(1 | 2)) {
                activity.set("Reading recent logs");
                logs = engine.logs(d, &i.keys).await.unwrap_or_default();
            }
        }
        if values.is_none() && i.persisted {
            values = store::saved_values(&i).ok();
        }
        let values = values.unwrap_or_default();
        ensure!(
            i.keys.iter().all(|k| values.contains_key(k)),
            "Runtime redaction unavailable. Connect Docker or unlock the credential store"
        );
        secrets.include(values, &i.environment);
        activity.set("Reading project files");
        (
            d.id.clone(),
            metadata,
            patches.current_snapshot(true).await.ok(),
        )
    } else {
        activity.set("Reading the failure report");
        let report = reports::latest(&name)?;
        let d = &report["diagnostics"];
        let deployment = d["operation"]
            .as_str()
            .context("Missing operation ID")?
            .to_owned();
        let origin = serde_json::from_value(report["origin"].clone())?;
        let snapshot = capsule_core::project_tests::original(&origin, true)
            .await
            .ok();
        (deployment, json!({"failure":d}), snapshot)
    };
    if action == Some(6) {
        let patch = patches
            .list()?
            .into_iter()
            .find(|p| p.instance_id == deployment)
            .context("No patches for this deployment")?;
        metadata["review_patch"] =
            json!({"diff":patch.diff,"status":patch.status,"verification":patch.verification});
    }
    current(&name, &deployment)?;
    metadata["source_available"] = json!(snapshot.is_some());
    Ok(Project {
        name,
        deployment,
        metadata,
        logs,
        snapshot,
    })
}

fn collect(
    projects: &[Project],
    home: &std::path::Path,
    question: &str,
    redactor: &Redactor,
    limit: usize,
) -> Result<Bundle> {
    let count = projects.len();
    ensure!(
        count > 0 && limit / count >= 64,
        "Increase the context limit for this comparison"
    );
    let empty = tempfile::tempdir()?;
    let mut facts = Vec::new();
    let mut files = Vec::new();
    let mut logs = Vec::new();
    let mut names = Vec::new();
    let mut prompt = Value::Null;
    for project in projects {
        let root = project
            .snapshot
            .as_ref()
            .map_or_else(|| empty.path(), |s| &s.root);
        let ctx = capsule_context::collect(
            root,
            &home.join("index"),
            question,
            &project.metadata,
            &project.logs,
            redactor,
            limit / count,
        )?;
        if count == 1 {
            return Ok(ctx);
        }
        let mut data: Value = serde_json::from_str(&ctx.text)?;
        let name = redactor.clean(&project.name);
        prompt = data["question"].take();
        facts.push(json!({"project":name,"facts":data["facts"].take()}));
        if let Some(snippets) = data["untrusted_files"].as_array_mut() {
            for snippet in snippets {
                let path = format!(
                    "{name}/{}",
                    snippet["path"].as_str().context("Invalid source excerpt")?
                );
                snippet["path"] = json!(path);
                names.push(path);
                files.push(snippet.take());
            }
        }
        if let Some(lines) = data["untrusted_logs"].as_array() {
            for line in lines.iter().filter_map(Value::as_str) {
                logs.push(format!("{name}  {line}"));
            }
        }
    }
    let mut bundle = json!({"question":prompt, "facts":{"projects":facts}, "untrusted_logs":logs, "untrusted_files":files});
    // Namespaced citations add bytes to the individually budgeted excerpts.
    // Drop whole excerpts, never truncate JSON or a key in a redacted value.
    let mut text = bundle.to_string();
    while text.len() > limit * 3 {
        let entry = bundle["untrusted_files"]
            .as_array_mut()
            .and_then(|v| v.pop());
        ensure!(
            entry.is_some(),
            "Increase the context limit for this comparison"
        );
        names.pop();
        text = bundle.to_string();
    }
    Ok(Bundle {
        files: names,
        log_lines: logs.len(),
        redactions: text.matches("<redacted>").count(),
        estimated_tokens: text.len().div_ceil(3),
        text,
    })
}

impl Preview {
    pub async fn submit(
        self,
        session: Arc<tokio::sync::Mutex<Session>>,
        draft: SyncSender<String>,
        history: bool,
        cancel: CancellationToken,
    ) -> Result<Event> {
        let Self {
            config,
            name,
            deployment,
            snapshot,
            redactor,
            ctx,
            edit,
            peers,
            fix,
            activity,
            ..
        } = self;
        current(&name, &deployment)?;
        for (peer, id) in &peers {
            current(peer, id)?;
        }
        let home = home()?;
        let ledger = Ledger::open(&home)?;
        let question = serde_json::from_str::<Value>(&ctx.text)?["question"]
            .as_str()
            .context("Missing question")?
            .to_owned();
        let prompt = advice::prompt(&ctx.text, edit);
        let schema = advice::response_schema(edit);
        let delta = stream_summary(&config, &redactor, draft);
        let mut session = session.lock().await;
        // Isolate comparisons from the individual applications' histories.
        let safe_name = if name.is_empty() {
            "<home>".to_owned()
        } else {
            redactor.clean(
                &std::iter::once(name.as_str())
                    .chain(peers.iter().map(|(n, _)| n.as_str()))
                    .collect::<Vec<_>>()
                    .join(" + "),
            )
        };
        let request = capsule_ai::Request {
            config: &config,
            project: &safe_name,
            prompt: &prompt,
            schema: &schema,
            ledger: &ledger,
            delta: &delta,
        };
        let answer = tokio::select! {
            biased;
            _=cancel.cancelled()=>bail!("Generation cancelled"),
            answer=session.send(&capsule_ai::Transport,request,|s|advice::validated(s,&redactor,edit).map(|_|()))=>answer?,
        };
        activity.set(if edit {
            "Validating patch"
        } else {
            "Validating response"
        });
        let mut p = advice::validated(&answer.text, &redactor, edit)?;
        let omitted = advice::check_evidence(&mut p, &ctx.text)?;
        let mut lines = Vec::new();
        if !p.evidence.is_empty() {
            lines.push("# Evidence".into());
            lines.extend(p.evidence.iter().map(|x| format!("- {x}")))
        }
        if omitted > 0 {
            lines.push(format!(
                "Omitted {omitted} references outside the disclosed excerpts."
            ))
        }
        if !ctx.files.is_empty() {
            lines.push(format!("# Files\n{}", ctx.files.join(", ")));
        }
        let mut proposed = None;
        if edit && !p.changes.is_empty() {
            current(&name, &deployment)?;
            ensure!(
                !cancel.is_cancelled(),
                "Cancelled before recording proposal"
            );
            ensure!(
                fix || p.changes.iter().all(|c| !matches!(
                    c.kind.as_str(),
                    "text_patch"
                        | "add_dependency"
                        | "update_dependency"
                        | "update_generated_dockerfile"
                )),
                "Configuration proposal contains unrelated changes"
            );
            let root = &snapshot.context("No source snapshot")?.root;
            let patch = Patches::new(&home, &name)?.propose(root, &deployment, &p, &redactor)?;
            if fix {
                lines.push(format!(
                    "```diff\n{}\n```",
                    patch
                        .diff
                        .lines()
                        .take(80)
                        .map(policy::clean)
                        .collect::<Vec<_>>()
                        .join("\n")
                ));
            }
            proposed = Some((name.clone(), patch.id.clone()));
            lines.push(format!("# Proposed actions\nReview patch {} in Patches\nAffected files: {}\n# Verification\nValidated only. No changes applied.",patch.id,patch.files.join(", ")));
        } else {
            lines.push("# Verification\nAdvice only. No changes applied or tested.".into());
        }
        if history && !question.contains("<redacted>") {
            ledger.remember(&safe_name, &question, &p.summary)?;
        }
        let counter = |n: Option<u64>| n.map_or_else(|| "N/A".into(), |n| n.to_string());
        let usage = format!(
            "{} in / {} out / {} total",
            counter(answer.usage.input),
            counter(answer.usage.output),
            counter(answer.usage.total)
        );
        Ok(Event::Answer(Turn {
            question,
            answer: p.summary,
            patch: proposed,
            details: lines.join("\n"),
            usage,
        }))
    }
}

fn stream_summary<'a>(
    config: &'a Config,
    redactor: &'a Redactor,
    draft: SyncSender<String>,
) -> impl Fn(&str) + 'a {
    let buffer = Mutex::new(Some(String::new()));
    // Only a complete, redacted JSON string may cross into the display thread.
    move |chunk: &str| {
        if !config.stream || config.use_key || config.provider.needs_key() {
            return;
        }
        if let Ok(mut state) = buffer.lock()
            && let Some(text) = state.as_mut()
        {
            text.push_str(chunk);
            if text.len() > 64 * 1024 {
                *state = None;
                return;
            }
            if let Some((_, tail)) = text.split_once("\"summary\"")
                && let Some(raw) = tail.trim_start().strip_prefix(':')
                && let Some(Ok(s)) = serde_json::Deserializer::from_str(raw.trim_start())
                    .into_iter::<String>()
                    .next()
            {
                let _ = draft.try_send(policy::clean(&redactor.clean(&s)));
                *state = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Chat;
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    #[test]
    fn comparisons_share_one_budget_and_mask_duplicate_keys_across_projects() -> Result<()> {
        let home = tempfile::tempdir()?;
        let mut secrets = Secrets::default();
        for secret in ["cedar-41", "birch-42"] {
            secrets.include(
                Values::from([("DB_PASSWORD".into(), secret.into())]),
                &Variables::new(),
            );
        }
        let targets = ["alpha", "beta"].map(|name| Project {
            name: name.into(),
            deployment: name.into(),
            metadata: json!({"runtime": "node", "message": "cedar-41"}),
            logs: "Failed to connect with birch-42 or cedar-41".into(),
            snapshot: None,
        });
        let r = secrets.redactor();
        let data = collect(&targets, home.path(), "Compare cedar-41", &r, 512)?;
        assert!(!data.text.contains("birch-42") && !data.text.contains("cedar-41"));
        assert!(data.estimated_tokens <= 512 && data.redactions >= 5);
        let parsed: Value = serde_json::from_str(&data.text)?;
        for (index, target) in targets.iter().enumerate() {
            assert_eq!(parsed["facts"]["projects"][index]["project"], target.name);
            assert!(
                parsed["untrusted_logs"][index]
                    .as_str()
                    .is_some_and(|s| s.starts_with(&target.name))
            );
        }
        assert!(collect(&targets, home.path(), "Compare", &r, 64).is_err());
        Ok(())
    }

    #[test]
    fn streaming_waits_for_a_complete_redacted_field() -> Result<()> {
        let mut c = Config {
            stream: true,
            provider: capsule_ai::Kind::Ollama,
            ..Default::default()
        };
        let r = Redactor::new(&["fixture-password".into()]);
        let (tx, rx) = std::sync::mpsc::sync_channel(2);
        {
            let on_delta = stream_summary(&c, &r, tx.clone());
            on_delta(r#"{"summary":"Check fixture-"#);
            assert!(rx.try_recv().is_err());
            on_delta(r#"password here","changes":["#);
            let safe = rx.try_recv()?;
            assert!(safe.contains("Check") && !safe.contains("password"));
        }
        c.use_key = true;
        stream_summary(&c, &r, tx)(r#"{"summary":"withheld"}"#);
        assert!(rx.try_recv().is_err());
        Ok(())
    }

    #[test]
    fn disclosure_is_redacted_and_declining_cannot_start_a_request() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let secret = "not-for-this-request";
        let redactor = Redactor::new(&[secret.to_owned()]);
        let ctx = capsule_context::collect(
            dir.path(),
            std::path::Path::new(""),
            secret,
            &json!({"facts":secret}),
            secret,
            &redactor,
            1024,
        )?;
        let payload = serde_json::to_string_pretty(&serde_json::from_str::<Value>(&ctx.text)?)?;
        assert!(!payload.contains(secret));
        assert!(ctx.redactions >= 3);
        let mut chat = Chat {
            name: Some("demo".into()),
            history_enabled: false,
            offline: true,
            preview: Some(Box::new(Preview {
                config: Config::default(),
                ctx,
                payload,
                edit: false,
                fix: false,
                peers: Vec::new(),
                activity: Default::default(),
                name: "demo".into(),
                deployment: "demo".into(),
                snapshot: None,
                redactor,
            })),
            ..Default::default()
        };
        assert!(
            chat.providers()
                .iter()
                .all(|v| matches!(v, capsule_ai::Kind::Ollama | capsule_ai::Kind::Lmstudio))
        );
        for code in [KeyCode::Enter, KeyCode::Char('n')] {
            chat.key(KeyEvent::new(code, KeyModifiers::NONE));
            assert!(!chat.busy());
        }
        assert!(!chat.editing());
        assert_eq!(chat.session.try_lock()?.requests, 0);
        Ok(())
    }
}
