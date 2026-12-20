mod admin;
mod diagnose;
mod project;
mod recovery;
mod review;
use super::*;
pub(super) use admin::admin;
use args::Intelligence;
use capsule_ai::{Config, Ledger, Session, providers};
use capsule_context::{Redactor, collect};
use capsule_core::{
    Prepared,
    source::{Origin, Snapshot, Source},
};
use capsule_patches::{Engine as Patches, Proposal};
pub(super) use diagnose::{doctor, instance};
pub(super) use project::analyze_project;
pub(super) use recovery::launch;
pub(super) use review::{init, patch, patches};
use std::fs;
use std::path::{Path, PathBuf};
type Output = (Value, bool);
fn home() -> Result<PathBuf> {
    let root = store::root()?.join("intelligence");
    ensure!(
        !root.try_exists()? || !policy::is_link(&fs::symlink_metadata(&root)?),
        "Invalid AI storage path"
    );
    Ok(root)
}
pub(super) fn validate(cmd: &Cmd, a: &Intelligence) -> Result<()> {
    ensure!(
        !a.scaffold || matches!(cmd, Cmd::Init { .. }),
        "--scaffold is available for init --ai"
    );
    ensure!(
        !a.auto_fix || matches!(cmd,Cmd::Run(r) if !r.dry_run && !r.all && !r.migrate),
        "--auto-fix requires a single live run without --migrate"
    );
    ensure!(
        !a.patch_only || matches!(cmd, Cmd::Fix(_) | Cmd::Run(_)),
        "--patch-only requires fix or run --ai"
    );
    ensure!(
        !a.patch_only || !matches!(cmd, Cmd::Run(_)) || a.ai,
        "Use --ai with --patch-only"
    );
    ensure!(
        !a.ai
            || matches!(
                cmd,
                Cmd::Analyze(_)
                    | Cmd::ExplainProject(_)
                    | Cmd::Ask { .. }
                    | Cmd::Chat(_)
                    | Cmd::Diagnose(_)
                    | Cmd::Fix(_)
                    | Cmd::Inspect(_)
                    | Cmd::Run(_)
                    | Cmd::Init { .. }
                    | Cmd::Doctor
                    | Cmd::Logs(_)
            ),
        "This command does not use --ai"
    );
    Ok(())
}
fn select_config(mut c: Config, k: Option<capsule_ai::Kind>) -> Config {
    if let Some(provider) = k {
        if c.provider != provider {
            c = Config {
                provider,
                local_only: c.local_only,
                ..Default::default()
            };
        }
        c.enabled = true;
    }
    c
}
fn settings(ai: &Intelligence) -> Result<Config> {
    let mut c = select_config(Config::read(&home()?)?, ai.provider);
    c.local_only |= ai.local_only;
    if let Some(m) = &ai.model {
        c.model = m.clone()
    }
    if let Some(n) = ai.context_limit {
        c.context_limit = n
    }
    if ai.stream || ai.no_stream {
        c.stream = ai.stream
    }
    Ok(c)
}

struct InputData<'a> {
    name: &'a str,
    root: &'a Path,
    facts: Value,
    logs: String,
    redactor: Redactor,
}
impl<'a> InputData<'a> {
    fn empty(name: &'a str, root: &'a Path, facts: Value) -> Self {
        Self {
            name,
            root,
            facts,
            logs: String::new(),
            redactor: Redactor::new(&[]),
        }
    }
    fn context(&self, question: &str, limit: usize) -> Result<capsule_context::Context> {
        collect(
            self.root,
            &home()?.join("index"),
            question,
            &self.facts,
            &self.logs,
            &self.redactor,
            limit,
        )
    }
}

struct Client<'a> {
    ui: &'a Ui,
    ai: &'a Intelligence,
    config: Config,
    ledger: Ledger,
    session: Session,
    allowed: bool,
    turns: Vec<Value>,
}
#[derive(Serialize)]
struct Answer {
    rejected_citations: usize,
    provider: capsule_ai::Kind,
    model: String,
    proposal: Proposal,
    usage: capsule_ai::Usage,
    context: Value,
}
fn preview(ctx: &capsule_context::Context, show: bool) -> Value {
    let mut v = json!({"files":ctx.files,"bytes":ctx.text.len(),"estimated_tokens":ctx.estimated_tokens,"log_lines":ctx.log_lines,"redactions":ctx.redactions});
    if show {
        v["payload"] = json!(ctx.text);
    }
    v
}
use capsule_patches::advice::{check_evidence, prompt, response_schema, validated};
impl<'a> Client<'a> {
    fn new(ui: &'a Ui, ai: &'a Intelligence) -> Result<Self> {
        let config = settings(ai)?;
        ensure!(
            config.enabled,
            "AI is disabled. Run cap ai setup or explicitly select --provider"
        );
        config.validate()?;
        Ok(Self {
            ui,
            ai,
            config,
            ledger: Ledger::open(&home()?)?,
            session: Session::default(),
            allowed: false,
            turns: vec![],
        })
    }
    fn permit(&mut self, ctx: &capsule_context::Context) -> Result<()> {
        let c = &self.config;
        let external = !providers::local(c);
        if !self.allowed && external || self.ai.show_context {
            self.ui.message("\n  Context preview");
            self.ui.field("Provider", c.provider.title());
            if let Some(base) = &c.endpoint {
                self.ui.field("Endpoint", base)
            }
            self.ui.field("Files", &ctx.files.len().to_string());
            self.ui.field("Log lines", &ctx.log_lines.to_string());
            self.ui.field(
                "Size",
                &format!(
                    "{} bytes, {} estimated tokens",
                    ctx.text.len(),
                    ctx.estimated_tokens
                ),
            );
            self.ui.field("Redactions", &ctx.redactions.to_string());
            if self.ai.show_context {
                self.ui.message(&ctx.text)
            }
        }
        if external && !self.allowed {
            if self.ui.interactive && !self.ui.quiet {
                self.ui
                    .message("[V] View context    [Y] Continue    [N] Cancel");
                loop {
                    match console::Term::stderr().read_key()? {
                        console::Key::Char('v' | 'V') => self.ui.message(&ctx.text),
                        console::Key::Char('y' | 'Y') => break,
                        _ => bail!("External disclosure cancelled"),
                    }
                }
            } else {
                ensure!(
                    self.ai.allow_send && self.ai.provider == Some(c.provider),
                    "External context blocked. Review interactively or explicitly use --provider with --allow-send. --yes cannot authorize AI disclosure"
                );
            }
            self.allowed = true;
        }
        Ok(())
    }
    async fn ask(&mut self, input: &InputData<'_>, question: &str, edit: bool) -> Result<Answer> {
        self.ui.message("Collecting context");
        let mut facts = input.facts.clone();
        if !self.turns.is_empty() {
            facts["recent_conversation"] =
                json!(self.turns.iter().rev().take(4).collect::<Vec<_>>())
        }
        let ctx = collect(
            input.root,
            &home()?.join("index"),
            question,
            &facts,
            &input.logs,
            &input.redactor,
            self.config.context_limit,
        )?;
        self.permit(&ctx)?;
        let c = &self.config;
        let body = prompt(&ctx.text, edit);
        let schema = response_schema(edit);
        let safe_name = input.redactor.clean(input.name);
        self.ui.message(if edit {
            "Generating patch proposal"
        } else {
            "Analyzing"
        });
        let stream =
            c.stream && !self.ui.json && !self.ui.quiet && !c.use_key && !c.provider.needs_key();
        let buffer = std::sync::Mutex::new(String::new());
        let shown = std::sync::atomic::AtomicBool::new(false);
        // Buffer through the end of the JSON string. Never print an unredacted fragment.
        let delta = |chunk: &str| {
            if stream
                && !shown.load(std::sync::atomic::Ordering::Relaxed)
                && let Ok(mut b) = buffer.lock()
            {
                b.push_str(chunk);
                if let Some((_, tail)) = b.split_once("\"summary\"")
                    && let Some(s) = tail.trim_start().strip_prefix(':')
                    && let Some(Ok(summary)) = serde_json::Deserializer::from_str(s.trim_start())
                        .into_iter::<String>()
                        .next()
                {
                    println!(
                        "  AI draft    {}",
                        policy::clean(&input.redactor.clean(&summary))
                    );
                    shown.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
        };
        let reply = self
            .session
            .send(
                &capsule_ai::Transport,
                capsule_ai::Request {
                    config: c,
                    project: &safe_name,
                    prompt: &body,
                    schema: &schema,
                    ledger: &self.ledger,
                    delta: &delta,
                },
                |s| validated(s, &input.redactor, edit).map(|_| ()),
            )
            .await?;
        let mut proposal = validated(&reply.text, &input.redactor, edit)?;
        let rejected_citations = check_evidence(&mut proposal, &ctx.text)?;
        if rejected_citations > 0 {
            self.ui.warning("Omitted model citations outside the supplied excerpts. Check the interpretation against local facts.");
        }
        if !shown.into_inner() {
            self.ui
                .field("AI suggestion", &policy::clean(&proposal.summary));
        }
        for s in &proposal.evidence {
            self.ui.message(&format!("  {}", policy::clean(s)));
        }
        let q = input.redactor.clean(question);
        if !self.ai.no_history && input.name != "<connectivity>" {
            self.ledger.remember(&safe_name, &q, &proposal.summary)?;
        }
        self.turns
            .push(json!({"question":q,"answer":proposal.summary}));
        Ok(Answer {
            rejected_citations,
            provider: c.provider,
            model: reply
                .model
                .map(|s| input.redactor.clean(&s))
                .unwrap_or_else(|| c.model.clone()),
            proposal,
            usage: reply.usage,
            context: preview(&ctx, self.ai.show_context),
        })
    }
}

fn write_new(path: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .context("Choose a writable, new output file")?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn citations_must_reference_disclosed_lines() -> Result<()> {
        let mut p = Proposal {
            category: "analysis".into(),
            summary: "Review".into(),
            evidence: vec![
                ".nvmrc:999".into(),
                "hidden/app.ts:42".into(),
                "server.js:5".into(),
            ],
            changes: vec![],
            requires_confirmation: false,
        };
        let payload = json!({"untrusted_files":[{"path":"server.js","lines":{"5":"start()"}}]});
        assert_eq!(check_evidence(&mut p, &payload.to_string())?, 2);
        assert_eq!(p.evidence, ["server.js:5"]);
        Ok(())
    }
}
