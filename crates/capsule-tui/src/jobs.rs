use crate::{
    actions::{Job, Op},
    app::{App, Screen},
    forms::{Dialog, bytes, clean},
    wizard::{Analysis, Page},
};
use anyhow::{Context, Result, bail, ensure};
use capsule_context::Redactor;
use capsule_core::{
    Interface, Pipeline, Report, Step, cache,
    management::{self, Action},
    store::{self, Instance, Store},
};
use capsule_detect::{
    Plan,
    env::{self, Values, Variables},
};
use capsule_patches::project_tests::{self, TestCommand};
use capsule_runtime::Engine;
use std::{
    path::PathBuf,
    sync::{Mutex, mpsc::Sender},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

pub enum Event {
    Begin(String),
    Step(String),
    Done(Result<Done>),
    Catalog(Option<cache::Catalog>),
}
pub enum Done {
    Message(String),
    View(String, Vec<String>),
    Launch(String),
    Env,
    Import(Values),
    Reveal(String),
    Scan(Box<Analysis>, Page),
    Paths(Vec<PathBuf>),
    Tests(String, Vec<TestCommand>),
}
struct Progress {
    tx: Sender<Event>,
    choices: Mutex<Vec<PathBuf>>,
    approved: bool,
}
impl Interface for Progress {
    fn begin(&self, stage: &str) {
        let _ = self.tx.send(Event::Begin(stage.to_owned()));
    }
    fn finish(&self, s: &Step) {
        let _ = self.tx.send(Event::Step(format!(
            "{:<30}  {:>6} ms   {}",
            s.stage, s.duration_ms, s.state
        )));
    }
    fn choose(&self, c: &[PathBuf]) -> Result<PathBuf> {
        if let Ok(mut choices) = self.choices.lock() {
            *choices = c.to_vec()
        }
        bail!("Choose an application")
    }
    fn configure(&self, _: &mut Variables, _: &mut Values) -> Result<()> {
        bail!("Use the environment page before launch")
    }
    fn clarify(&self, _: &mut Plan) -> Result<()> {
        bail!("Set an explicit launch command in the configuration step")
    }
    fn approve(&self, _: &Report) -> Result<bool> {
        Ok(self.approved)
    }
    fn temporary(&self) -> Result<bool> {
        Ok(false)
    }
}
fn redact(lines: &str) -> Vec<String> {
    Redactor::new(&[])
        .clean(lines)
        .lines()
        .take(2000)
        .map(clean)
        .collect()
}
fn diagnostic_lines(v: &serde_json::Value) -> Vec<String> {
    let field = |obj: &serde_json::Value, k: &str| match &obj[k] {
        serde_json::Value::String(s) => clean(s),
        serde_json::Value::Null => "Unknown".into(),
        value => value.to_string(),
    };
    let mut lines = vec![];
    for (label, k) in [
        ("State", "state"),
        ("Health", "health"),
        ("Running", "running"),
        ("Exit code", "exit_code"),
        ("Restarts", "restart_count"),
        ("Out of memory", "oom"),
        ("Private network", "attached_to_instance_network"),
        ("Internal port", "internal_port"),
        ("Local port", "external_port"),
    ] {
        lines.push(format!("{label:20} {}", field(v, k)));
    }
    for service in v["services"].as_array().into_iter().flatten() {
        lines.push(format!(
            "{} {}   Running {}   Health {}",
            field(service, "provider"),
            field(service, "version"),
            field(service, "running"),
            field(service, "health")
        ))
    }
    lines
}

fn message(s: &str) -> Result<Done> {
    Ok(Done::Message(s.to_owned()))
}

pub fn spawn(job: Job, offline: bool, tx: Sender<Event>, cancel: CancellationToken) {
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||handle.block_on(management::CANCEL.scope(cancel.clone(),async{
 let safe=job.read_only();
 let action=perform(job,offline,tx.clone(),cancel.clone());
 if safe{tokio::select!{r=action=>r,_=cancel.cancelled()=>Err(anyhow::anyhow!("Cancelled"))}}else{action.await}
 })))).unwrap_or_else(|_|Err(anyhow::anyhow!("Background worker failed. Review cap doctor")));
        let _ = tx.send(Event::Done(result));
    });
}
pub fn catalog(tx: Sender<Event>, prune: bool) {
    tokio::task::spawn_blocking(move || {
        let _ = tx.send(Event::Catalog(cache::catalog(false, prune).ok()));
    });
}

async fn perform(
    job: Job,
    offline: bool,
    tx: Sender<Event>,
    cancel: CancellationToken,
) -> Result<Done> {
    let ui = Progress {
        tx,
        choices: Mutex::new(vec![]),
        approved: matches!(job, Job::Launch(..)),
    };
    let mut pipe = Pipeline::new(&ui);
    match job {
        Job::Scan(request, page) => {
            let p = match pipe.analyze(&request).await {
                Ok(p) => p,
                Err(e) => {
                    if let Ok(mut paths) = ui.choices.lock()
                        && !paths.is_empty()
                    {
                        return Ok(Done::Paths(std::mem::take(&mut *paths)));
                    }
                    return Err(e);
                }
            };
            let fingerprint = cache::fingerprint(&p.snapshot.root)?;
            let files = capsule_detect::files(&p.snapshot.root)?;
            Ok(Done::Scan(
                Box::new(Analysis {
                    report: p.report,
                    fingerprint,
                    files,
                }),
                page,
            ))
        }
        Job::Launch(mut req, browser) => {
            req.cancel = cancel.clone();
            let p =
                tokio::select! {r=pipe.analyze(&req)=>r?,_=cancel.cancelled()=>bail!("Cancelled")};
            pipe.capture_failure = true;
            let secrets = p.values.values().cloned().collect::<Vec<_>>();
            let i = match pipe.launch(p, &req).await {
                Ok(i) => i,
                Err(e) => {
                    let r = Redactor::new(&secrets);
                    let logs = r.clean(&pipe.failure_logs);
                    for l in logs
                        .lines()
                        .rev()
                        .take(50)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                    {
                        let _ = ui
                            .tx
                            .send(Event::Step(clean(l).chars().take(512).collect()));
                    }
                    bail!("{}: {}", pipe.current, r.clean(&e.to_string()))
                }
            };
            if browser {
                let _ = open::that_detached(i.deployment.url());
            }
            Ok(Done::Launch(i.name))
        }
        Job::Copy(text) => {
            arboard::Clipboard::new()
                .context("System clipboard unavailable")?
                .set_text(text)
                .context("Clipboard write failed")?;
            message("Copied to clipboard")
        }
        Job::Usage => {
            let rows = capsule_ai::Ledger::open(&crate::intelligence::worker::home()?)?.usage()?;
            Ok(Done::View(
                "AI usage".into(),
                rows.into_iter()
                    .map(|v| {
                        let get = |key: &str| match &v[key] {
                            serde_json::Value::String(s) => s.clone(),
                            serde_json::Value::Null => "N/A".into(),
                            v => v.to_string(),
                        };
                        format!(
                            "{}   {} / {}   {} requests   {} in   {} out   {} failed",
                            get("instance"),
                            get("provider"),
                            get("model"),
                            get("requests"),
                            get("input"),
                            get("output"),
                            get("failed")
                        )
                    })
                    .collect(),
            ))
        }
        Job::Doctor => Ok(Done::View(
            "Diagnostics".into(),
            capsule_core::doctor::doctor()
                .await
                .into_iter()
                .map(|c| {
                    format!(
                        "{}  {:24} {}",
                        if c.ok { "+" } else { "!" },
                        c.check,
                        clean(&c.detail)
                    )
                })
                .collect(),
        )),
        Job::Import(path) => {
            let file = path
                .file_name()
                .and_then(|s| s.to_str())
                .context("Choose a dotenv file")?;
            ensure!(
                capsule_security::excluded(file, false)
                    && (file.starts_with(".env") || file.ends_with(".env")),
                "For build safety select .env, .env.local or NAME.env"
            );
            let meta = std::fs::symlink_metadata(&path)?;
            ensure!(
                meta.is_file() && !capsule_security::is_link(&meta) && meta.len() <= 1024 * 1024,
                "Select a regular .env file up to 1 MiB"
            );
            Ok(Done::Import(env::dotenv(&std::fs::read_to_string(path)?)?))
        }
        Job::Inspect(i) => {
            let snap = project_tests::original(&i.origin, offline).await?;
            let files = capsule_detect::files(&snap.root)?;
            let p =
                capsule_detect::detect(&snap.root, &snap.fallback, &files, &Default::default())?;
            let mut lines = crate::draw::details(&i, None);
            lines.extend(redact(&format!("\nCurrent source plan\nPackage manager   {}\nInstall   {}\nBuild     {}\nStart     {}\nFiles     {}",p.manager.as_deref().unwrap_or("-"),p.install.as_deref().unwrap_or("-"),p.build.as_deref().unwrap_or("-"),p.start.as_deref().unwrap_or("-"),files.len())));
            Ok(Done::View("Configuration".into(), lines))
        }
        Job::Service(i, s, add) => {
            let db = Store::open()?;
            let e = Engine::connect().await?.offline(offline);
            management::edit_service_owned(&db, &e, &i.name, s, add, Some(&i.deployment.operation))
                .await?;
            message("Services updated")
        }
        Job::Control(i, kind, op) => {
            let db = Store::open()?;
            let e = Engine::connect().await?.offline(offline);
            if let Some(kind) = kind {
                let _g = db.lock(&i.name)?;
                ensure!(
                    db.get(&i.name)?.deployment.operation == i.deployment.operation,
                    "Instance changed. Review it again"
                );
                let d = &i.deployment;
                let s = d
                    .services
                    .iter()
                    .find(|s| s.spec.kind == kind)
                    .context("Service no longer exists")?;
                if matches!(op, Op::Stop | Op::Restart) {
                    e.service_stop(d, s).await?
                }
                if matches!(op, Op::Start | Op::Restart) {
                    e.service_start(d, s).await?
                }
            } else {
                let action = match op {
                    Op::Start => Action::Start,
                    Op::Stop => Action::Stop,
                    Op::Restart => Action::Restart,
                    Op::Remove => Action::Remove,
                    Op::Purge => Action::Purge(
                        i.deployment
                            .services
                            .iter()
                            .filter_map(|s| s.volume.clone())
                            .collect(),
                    ),
                };
                management::change_owned(&db, &e, &i.name, action, Some(&i.deployment.id)).await?;
            }
            message("Operation completed")
        }
        Job::Diagnose(i) => {
            let e = Engine::connect().await?;
            let v = e.diagnostics(&i.deployment).await?;
            Ok(Done::View(
                format!("Diagnostics / {}", i.name),
                diagnostic_lines(&v),
            ))
        }
        Job::Reveal(i, key) => {
            let e = Engine::connect().await?;
            let values = store::load_values(&i, &e).await?;
            let v = values.get(&key).context("Value unavailable")?;
            Ok(Done::Reveal(format!("{key}   {}", clean(v))))
        }
        Job::Environment(i, edits, generated, apply) => {
            let e = Engine::connect().await?.offline(offline);
            let mut values = store::load_values(&i, &e).await?;
            let mut vars = i.environment.clone();
            for (k, v) in edits {
                if let Some(value) = v {
                    let var = vars.entry(k.clone()).or_default();
                    var.sources.insert("Command Center".to_owned());
                    var.classify(&k);
                    values.insert(k, value);
                } else {
                    values.remove(&k);
                }
            }
            capsule_core::services::update_states(&mut vars, &values);
            for k in generated {
                if let Some(v) = vars.get_mut(&k) {
                    v.state = "Generated".into()
                }
            }
            let missing = env::missing(&vars, &values);
            ensure!(
                missing.is_empty(),
                "Missing required variables: {}",
                missing.join(", ")
            );
            if !apply {
                return message("Required environment values are present");
            }
            let temporary = i.deployment.temporary_env || (!i.persisted && !i.keys.is_empty());
            management::replace_environment(&Store::open()?, &e, &i, vars, &values, temporary)
                .await?;
            Ok(Done::Env)
        }
        Job::Discover(n) => {
            let commands = project_tests::discover(&n, offline).await?;
            if commands.is_empty() {
                return message("No tests detected");
            }
            Ok(Done::Tests(n, commands))
        }
        Job::Test(name, commands) => {
            let suite = project_tests::execute(&name, &commands, offline).await?;
            let mut rows = vec![];
            for result in suite {
                rows.push(format!(
                    "{}   {}   {} ms   exit {}",
                    if result.passed { "Passed" } else { "Failed" },
                    result.test.command,
                    result.duration_ms,
                    result.exit_code
                ));
                rows.extend(redact(&result.output));
            }
            Ok(Done::View(format!("Test results / {name}"), rows))
        }
        Job::Prune => {
            let report = cache::catalog(false, true)?;
            Ok(Done::Message(format!(
                "Pruned {} cache entries",
                report.removed
            )))
        }
        Job::Setup | Job::Shell(..) | Job::Assisted(..) => {
            bail!("Requires interactive terminal handoff")
        }
    }
}
pub async fn shell(
    i: &Instance,
    kind: Option<capsule_services::Kind>,
    connect: bool,
) -> Result<()> {
    let e = Engine::connect().await?;
    let d = &i.deployment;
    if let Some(k) = kind {
        let s = d
            .services
            .iter()
            .find(|s| s.spec.kind == k)
            .context("Missing service")?;
        e.service_console(d, s, connect).await
    } else {
        e.shell(d).await
    }
}
impl App {
    pub fn receive(&mut self, event: Event) {
        match event {
            Event::Begin(stage) => self.activity = Some(stage),
            Event::Step(line) => {
                self.activity = None;
                self.stages.push(line);
                if self.stages.len() > 100 {
                    self.stages.remove(0);
                }
            }
            Event::Catalog(v) => {
                if let Some(c) = v {
                    self.cache_bytes = Some(c.bytes);
                    self.catalog = c
                        .entries
                        .into_iter()
                        .take(40)
                        .map(|v| (v.repository, v.commit))
                        .collect()
                }
            }
            Event::Done(mut out) => {
                self.activity = None;
                let label = self
                    .busy
                    .take()
                    .map(|(name, t, _)| format!("{name}  {:.2}s", t.elapsed().as_secs_f64()))
                    .unwrap_or_default();

                if self.home_result(&mut out, &label) {
                    return;
                }
                match out {
                    Err(e) => {
                        let msg = clean(&Redactor::new(&[]).clean(&e.to_string()));
                        if let Some(w) = &mut self.wizard
                            && label.starts_with("Launch")
                        {
                            w.page(Page::Failed);
                            w.error = msg.clone()
                        }
                        self.notify(msg, true)
                    }
                    Ok(done) => {
                        if self.screen != Screen::Home || !matches!(done, Done::Scan(..)) {
                            self.note(label);
                        }
                        match done {
                            Done::Message(msg) => self.note(msg),
                            Done::Launch(n) => {
                                self.wizard = None;
                                self.name = Some(n.clone());
                                self.enter(Screen::Applications);
                                self.name = Some(n.clone());
                                self.note(format!("{n} is ready"))
                            }
                            Done::Env => {
                                self.edits.clear();
                                self.generated.clear();
                                self.note(
                                    "Updated environment. The previous writable layer was retired.",
                                )
                            }
                            Done::Import(values) => {
                                if let Err(e) = self.import_env(values) {
                                    self.notify(e.to_string(), true)
                                }
                            }
                            Done::Reveal(value) => self.reveal = Some((value, Instant::now())),
                            Done::View(title, lines) => self.view(&title, lines),
                            Done::Scan(a, page) => {
                                if let Some(w) = &mut self.wizard {
                                    w.seed(a, page)
                                } else if let Some(w) = &mut self.home.pending {
                                    w.seed(a, page)
                                }
                            }
                            Done::Paths(paths) => {
                                if let Some(w) = &mut self.wizard {
                                    w.paths = paths;
                                    w.page(Page::Choose)
                                }
                            }
                            Done::Tests(name, tests) => {
                                let mut prompt = format!(
                                    "Run isolated tests for {name}? No production environment or persistent data.\n"
                                );
                                for c in &tests {
                                    prompt += &format!(
                                        "{}   {} CPU   {}   {} PIDs\n{}\nTemporary services: {}\n",
                                        c.command,
                                        c.cpu,
                                        bytes(Some(c.memory)),
                                        c.pids,
                                        c.script.as_deref().unwrap_or(""),
                                        c.services.join(", ")
                                    );
                                }
                                self.modal =
                                    Some(Dialog::Confirm(prompt, Box::new(Job::Test(name, tests))));
                            }
                        }
                    }
                }
            }
        }
    }
}
