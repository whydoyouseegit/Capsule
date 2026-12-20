//! Home shares the reviewed request and transport with the full Intelligence screen.
//! Drafts, model selection and context stay scoped to the current session.
use super::{
    Chat, Event, Preview, Query, Turn, backend, providers, render::markdown, worker::Task,
};
use crate::theme::Theme;
use anyhow::{Result, ensure};
use capsule_ai::{Config, Kind, Session};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{style::Stylize, text::Line};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, mpsc};
use tokio::runtime::Handle;

#[derive(Default, Clone)]
pub(super) struct Activity(Arc<Mutex<&'static str>>);

impl Activity {
    pub fn set(&self, label: &'static str) {
        if let Ok(mut stage) = self.0.lock() {
            *stage = label;
        }
    }
}

#[derive(Default)]
pub(super) struct HomeChat {
    saved: Config,
    config: Config,
    offline: bool,
    models: Vec<String>,
    task: Option<Task<Event>>,
    activity: Activity,
    last_stage: &'static str,
    session: Arc<tokio::sync::Mutex<Session>>,
    scope: Vec<String>,
    recent: Vec<Value>,
    preview: Option<Box<Preview>>,
    compact: Vec<String>,
    raw: bool,
    tokens: Option<usize>,
    draft: String,
    stream: Option<mpsc::Receiver<String>>,
    output: Option<Result<Turn, String>>,
    patch: Option<(String, String)>,
}

// The default review is a summary. R always reveals the full sanitized
// disclosure, including prior context, and never starts a request.
fn disclosure(p: &Preview) -> Vec<String> {
    let c = &p.config;
    let provider = c.provider.title();
    let model = if c.model.is_empty() {
        "Provider default"
    } else {
        &c.model
    };
    let dest = c.endpoint.as_deref().unwrap_or(provider);
    let access = if providers::local(c) {
        "Loopback"
    } else {
        "External"
    };
    let mode = if p.edit { "Proposal only" } else { "Read only" };
    let mut lines = vec![
        format!("{provider}  /  {model}    {access}    {mode}"),
        format!("Destination   {dest}"),
        format!(
            "{} files    {} log lines    {} bytes    ~{} tokens    {} redactions",
            p.ctx.files.len(),
            p.ctx.log_lines,
            p.ctx.text.len(),
            p.ctx.estimated_tokens,
            p.ctx.redactions
        ),
    ];
    let Ok(data) = serde_json::from_str::<Value>(&p.ctx.text) else {
        return lines;
    };
    if let Some(q) = data["question"].as_str() {
        lines.push(format!("Question   {q}"));
    }
    let facts = &data["facts"];
    let projects = facts["projects"].as_array();
    let parts: Vec<_> = projects.map_or_else(
        || vec![facts],
        |ps| ps.iter().map(|p| &p["facts"]).collect(),
    );
    for (n, item) in parts.iter().enumerate() {
        let project = projects
            .and_then(|ps| ps.get(n))
            .and_then(|p| p["project"].as_str())
            .or_else(|| item["name"].as_str())
            .or_else(|| item["failure"]["name"].as_str())
            .unwrap_or("Session");
        let fields = item
            .as_object()
            .into_iter()
            .flat_map(|m| m.iter())
            .filter(|(_, v)| !v.is_null() && !v.as_array().is_some_and(Vec::is_empty))
            .map(|(key, _)| key.replace('_', " "))
            .collect::<Vec<_>>();
        if !fields.is_empty() {
            lines.push(format!("{project}   {}", fields.join(", ")));
        }
        if let Some(turns) = item["recent_conversation"]
            .as_array()
            .filter(|v| !v.is_empty())
        {
            lines.push(format!("Previous exchanges included   {}", turns.len()));
        }
    }
    if !p.ctx.files.is_empty() {
        lines.push(format!("Files   {}", p.ctx.files.join(", ")));
    }
    for f in data["untrusted_files"]
        .as_array()
        .into_iter()
        .flatten()
        .take(4)
    {
        if let (Some(path), Some((line, text))) = (
            f["path"].as_str(),
            f["lines"].as_object().and_then(|ls| ls.iter().next()),
        ) {
            let excerpt = text
                .as_str()
                .unwrap_or("")
                .chars()
                .take(100)
                .collect::<String>();
            lines.push(format!("  {path}:{line}  {excerpt}"));
        }
    }
    for line in data["untrusted_logs"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .take(3)
        .filter_map(Value::as_str)
    {
        lines.push(format!(
            "Log   {}",
            line.chars().take(160).collect::<String>()
        ));
    }
    lines
}

impl HomeChat {
    pub fn busy(&self) -> bool {
        self.task.is_some()
    }

    fn available(&self) -> Result<()> {
        ensure!(
            !self.busy() && self.preview.is_none(),
            "Finish or cancel the current review first"
        );
        Ok(())
    }

    pub fn cancel(&mut self) -> bool {
        if !self.busy() && self.preview.is_none() {
            return false;
        }
        self.task = None;
        self.preview = None;
        self.stream = None;
        self.draft.clear();
        self.output = Some(Err("Cancelled".into()));
        true
    }

    pub fn tick(&mut self) -> bool {
        let mut dirty = false;
        if self.busy()
            && let Ok(label) = self.activity.0.lock()
            && self.last_stage != *label
        {
            self.last_stage = *label;
            dirty = true;
        }
        if let Some(rx) = &self.stream {
            while let Ok(s) = rx.try_recv() {
                self.draft = s;
                dirty = true;
            }
        }
        let Some(result) = self.task.as_ref().and_then(Task::poll) else {
            return dirty;
        };
        self.task = None;
        self.stream = None;
        self.draft.clear();
        match result {
            Err(e) => self.output = Some(Err(e)),
            Ok(Event::Preview(p)) => {
                self.tokens = Some(p.ctx.estimated_tokens);
                self.compact = disclosure(&p);
                self.raw = false;
                self.preview = Some(p);
            }
            Ok(Event::Answer(t)) => {
                if !t.question.contains("<redacted>") {
                    self.recent
                        .push(json!({"question":t.question,"answer":t.answer}));
                    if self.recent.len() > 4 {
                        self.recent.remove(0);
                    }
                }
                self.patch.clone_from(&t.patch);
                self.output = Some(Ok(t));
            }
            Ok(Event::Models(v)) => self.models = v,
            Ok(Event::Loaded(..) | Event::Cleared) => {}
        }
        true
    }
}

impl Chat {
    pub(crate) fn home_configure(&mut self, cfg: &Config, offline: bool) {
        let h = &mut self.home;
        if serde_json::to_value(&h.saved).ok() != serde_json::to_value(cfg).ok()
            || h.offline != offline
        {
            h.cancel();
            h.offline = offline;
            h.saved = cfg.clone();
            h.config = cfg.clone();
            h.models.clear();
            h.recent.clear();
        }
    }

    pub(crate) fn home_config(&self) -> &Config {
        &self.home.config
    }
    pub(crate) fn home_context(&self) -> Option<usize> {
        self.home.tokens
    }
    pub(crate) fn home_patch(&self) -> Option<(&str, &str)> {
        self.home
            .patch
            .as_ref()
            .map(|(n, id)| (n.as_str(), id.as_str()))
    }

    pub(crate) fn home_provider_list(&self) -> Vec<Kind> {
        let h = &self.home;
        capsule_ai::ALL
            .into_iter()
            .filter(|k| {
                if *k == Kind::Compatible && h.saved.provider != *k {
                    return false;
                }
                !(h.offline || h.saved.local_only) || matches!(k, Kind::Ollama | Kind::Lmstudio)
            })
            .collect()
    }

    pub(crate) fn home_provider(&mut self, kind: Kind) -> Result<()> {
        ensure!(
            self.home_provider_list().contains(&kind),
            "Provider is unavailable under the active privacy policy"
        );
        let h = &mut self.home;
        h.available()?;
        let mut c = if h.saved.provider == kind {
            h.saved.clone()
        } else {
            Config {
                provider: kind,
                endpoint: None,
                use_key: false,
                model: String::new(),
                input_rate: None,
                output_rate: None,
                ..h.saved.clone()
            }
        };
        c.enabled = true;
        c.validate()?;
        ensure!(
            !h.offline || providers::local(&c),
            "Offline mode requires local inference"
        );
        if h.config.provider != kind {
            h.recent.clear();
        }
        h.config = c;
        h.models.clear();
        Ok(())
    }

    pub(crate) fn home_model(&mut self, model: String) -> Result<()> {
        let h = &mut self.home;
        h.available()?;
        let mut c = h.config.clone();
        c.model = model;
        c.validate()?;
        ensure!(
            c.provider.cli() || !c.model.is_empty(),
            "Choose a model identifier"
        );
        h.config = c;
        Ok(())
    }

    pub(crate) fn home_models(&mut self) -> Result<()> {
        let h = &mut self.home;
        h.available()?;
        let c = h.config.clone();
        ensure!(c.enabled, "AI is off. Choose /ai setup to get started.");
        ensure!(
            !h.offline || providers::local(&c),
            "Offline mode requires a local model"
        );
        ensure!(
            !c.provider.cli(),
            "This CLI does not list model IDs. Use /model <id> or its default."
        );
        h.models.clear();
        h.activity.set("Discovering models");
        h.task = Some(Task::spawn("Discovering models", move |token| {
            Handle::current().block_on(async {
                tokio::select! {
                    _=token.cancelled()=>anyhow::bail!("Cancelled"),
                    result=backend::models(c)=>result
                }
            })
        }));
        Ok(())
    }
    pub(crate) fn home_model_list(&self) -> &[String] {
        &self.home.models
    }

    pub(crate) fn home_ask(
        &mut self,
        mut names: Vec<String>,
        question: String,
        offline: bool,
        fix: bool,
    ) -> Result<()> {
        let h = &mut self.home;
        h.available()?;
        ensure!(
            h.config.enabled,
            "AI is off. Choose /ai setup to get started."
        );
        h.config.validate()?;
        ensure!(
            h.config.provider.cli() || !h.config.model.is_empty(),
            "Choose /model before asking a question."
        );
        ensure!(
            !(offline || h.offline) || providers::local(&h.config),
            "Offline mode requires local inference"
        );
        let mut seen = std::collections::BTreeSet::new();
        names.retain(|name| seen.insert(name.to_ascii_lowercase()));
        for name in &names {
            capsule_security::name(name)?;
        }
        ensure!(
            names.len() <= 8,
            "Compare up to eight projects per question"
        );
        ensure!(
            !fix || names.len() == 1,
            "Select one project with /fix @name"
        );
        ensure!(fix || !question.trim().is_empty(), "Enter a question");
        let question = if fix && question.trim().is_empty() {
            "Diagnose the observed failure. Propose a minimal reversible fix only if supported by the evidence.".into()
        } else {
            question
        };
        if h.scope != names {
            h.recent.clear();
            h.scope.clone_from(&names);
        }
        h.patch = None;
        let want_logs = fix
            || question.split(|ch: char| !ch.is_alphanumeric()).any(|s| {
                matches!(
                    s.to_lowercase().as_str(),
                    "logs" | "log" | "crash" | "crashing" | "логи" | "логов"
                )
            });
        h.activity.set(if names.is_empty() {
            "Preparing conversation"
        } else {
            "Reading project configuration"
        });
        let mut projects = names.into_iter();
        let request = Query {
            name: projects.next().unwrap_or_default(),
            peers: projects.collect(),
            activity: h.activity.clone(),
            question,
            config: h.config.clone(),
            offline: offline || h.offline,
            action: want_logs.then_some(1),
            recent: h.recent.clone(),
            selected_logs: None,
            fix,
        };
        h.task = Some(Task::spawn("Collecting context", move |token| {
            Handle::current().block_on(async {
                tokio::select! {
                    _=token.cancelled()=>anyhow::bail!("Cancelled"),
                    result=request.prepare()=>result,
                }
            })
        }));
        Ok(())
    }

    pub(crate) fn home_activity(&self) -> Option<String> {
        let h = &self.home;
        let task = h.task.as_ref()?;
        let label = h.activity.0.lock().map(|s| *s).unwrap_or(task.label);
        if h.draft.is_empty() {
            Some(label.into())
        } else {
            Some(format!("{label}  /  Draft pending validation\n{}", h.draft))
        }
    }
    pub(crate) fn home_last_context(&self) -> Vec<String> {
        if self.home.compact.is_empty() {
            vec!["No context prepared in this session.".into()]
        } else {
            self.home.compact.clone()
        }
    }
    pub(crate) fn home_preview(&self) -> Option<Vec<String>> {
        let h = &self.home;
        let p = h.preview.as_ref()?;
        let mut lines = vec![format!(
            "Y Send    N Cancel    R {}    PgUp/PgDn Scroll",
            if h.raw { "Summary" } else { "Full payload" }
        )];
        if h.raw {
            lines.extend(h.compact.iter().take(3).cloned());
            lines.extend(p.payload.lines().map(String::from));
        } else {
            lines.extend(h.compact.iter().cloned())
        }
        Some(lines)
    }

    pub(crate) fn home_preview_key(&mut self, k: KeyEvent) {
        let h = &mut self.home;
        if h.preview.is_none()
            || k.kind != KeyEventKind::Press
            || k.modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return;
        }
        match k.code {
            KeyCode::Esc | KeyCode::Char('n' | 'N') => {
                h.cancel();
            }
            KeyCode::Char('r' | 'R') => h.raw = !h.raw,
            KeyCode::Char('y' | 'Y') => {
                let Some(p) = h.preview.take() else { return };
                let (tx, rx) = mpsc::sync_channel(1);
                h.stream = Some(rx);
                let session = h.session.clone();
                let history = self.history_enabled;
                let label = if p.edit {
                    "Preparing changes"
                } else {
                    "Analyzing"
                };
                h.activity.set(label);
                h.task = Some(Task::spawn(label, move |token| {
                    Handle::current().block_on(p.submit(session, tx, history, token))
                }));
            }
            _ => {}
        }
    }

    pub(crate) fn home_update(&mut self, width: usize, t: &Theme) -> Option<Vec<Line<'static>>> {
        let mut lines = Vec::new();
        match self.home.output.take()? {
            Err(e) => lines.push(Line::from(e).fg(t.warning)),
            Ok(turn) => {
                lines.extend(
                    turn.question
                        .lines()
                        .map(|s| Line::from(s.to_owned()).fg(t.secondary)),
                );
                lines.push(Line::from(vec![
                    "Capsule   ".fg(t.accent).bold(),
                    turn.usage.fg(t.muted),
                ]));
                markdown(&mut lines, &turn.answer, t, width);
                markdown(&mut lines, &turn.details, t, width);
            }
        }
        Some(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;
    fn local() -> Config {
        Config {
            provider: Kind::Ollama,
            model: "test-local".into(),
            enabled: true,
            local_only: true,
            ..Default::default()
        }
    }

    #[test]
    fn session_overrides_cannot_escape_privacy_policy_or_edit_two_projects() -> Result<()> {
        let mut chat = Chat::default();
        assert!(chat.home_ask(vec![], "Hello".into(), false, false).is_err());
        chat.home_configure(
            &Config {
                enabled: false,
                ..local()
            },
            false,
        );
        assert!(chat.home_models().is_err() && !chat.busy());
        chat.home_configure(&local(), true);
        assert!(chat.home_provider(Kind::Openai).is_err());
        assert!(chat.home_model("--invalid".into()).is_err());
        chat.home_model("selected".into())?;
        chat.home_configure(&local(), true);
        assert_eq!(chat.home_config().model, "selected");
        assert!(
            chat.home_ask(
                vec!["alpha".into(), "beta".into()],
                "Fix".into(),
                true,
                true
            )
            .is_err()
        );
        assert!(!chat.busy());
        Ok(())
    }

    #[tokio::test]
    async fn home_disclosure_needs_explicit_consent_even_for_local_models() -> Result<()> {
        let mut chat = Chat::default();
        chat.home_configure(&local(), true);
        chat.home_ask(
            vec![],
            "Пример TOKEN=super-secret-value".into(),
            true,
            false,
        )?;
        tokio::time::timeout(std::time::Duration::from_secs(8), async {
            while chat.home.busy() {
                chat.home.tick();
                tokio::task::yield_now().await;
            }
        })
        .await?;
        let summary = chat.home_preview().context("Review missing")?.join("\n");
        assert!(summary.contains("Пример") && summary.contains("Loopback"));
        assert!(!summary.contains("super-secret-value") && !summary.contains("untrusted_files"));
        chat.home_preview_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
        let full = chat.home_preview().context("Review missing")?.join("\n");
        assert!(full.contains("untrusted_files") && !full.contains("super-secret-value"));
        chat.home_preview_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL));
        assert!(chat.home_preview().is_some());
        chat.home_preview_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(chat.home_preview().is_none() && !chat.home.busy());
        assert_eq!(chat.home.session.lock().await.requests, 0);
        let t = crate::theme::load("capsule-native", "truecolor", false, false)?;
        assert!(chat.home_update(80, &t).is_some());
        assert!(chat.home_update(80, &t).is_none());
        Ok(())
    }
}
