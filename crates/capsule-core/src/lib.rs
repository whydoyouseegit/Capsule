pub mod cache;
pub mod doctor;
pub mod management;
pub mod project_tests;
pub mod services;
pub mod source;
pub mod store;
mod tuning;
pub use tuning::Tuning;

use anyhow::{Context, Result, bail, ensure};
use capsule_detect::{
    self as detect, Overrides, Plan,
    env::{self, Values, Variables},
};
use capsule_runtime::{Deployment, Engine};
use capsule_security as policy;
use serde::Serialize;
use source::{Origin, Snapshot, Source};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use store::{Instance, Status, Store, now};
use uuid::Uuid;

pub trait Interface {
    fn begin(&self, stage: &str);
    fn finish(&self, stage: &Step);
    fn choose(&self, candidates: &[PathBuf]) -> Result<PathBuf>;
    fn select_apps(&self, _root: &Path, choices: &[PathBuf], _all: bool) -> Result<Vec<PathBuf>> {
        Ok(vec![self.choose(choices)?])
    }
    fn configure(&self, vars: &mut Variables, values: &mut Values) -> Result<()>;
    fn clarify(&self, plan: &mut Plan) -> Result<()>;
    fn approve(&self, plan: &Report) -> Result<bool>;
    fn temporary(&self) -> Result<bool>;
    fn service(
        &self,
        _f: &capsule_services::detect::Finding,
        _vars: &mut Variables,
        _values: &mut Values,
    ) -> Result<Option<capsule_services::Kind>> {
        Ok(None)
    }
    fn migrate(&self, _d: &Deployment) -> Result<bool> {
        Ok(false)
    }
}

#[derive(Serialize, Debug)]
pub struct Step {
    pub stage: &'static str,
    pub cached: bool,
    pub state: &'static str,
    pub duration_ms: u128,
}
pub struct Pipeline<'a> {
    pub ui: &'a dyn Interface,
    pub steps: Vec<Step>,
    pub current: &'static str,
    pub capture_failure: bool,
    pub failure_logs: String,
    pub failure_state: Option<serde_json::Value>,
    started: Instant,
    cached: bool,
}

macro_rules! step {
    ($pipeline:expr, $stage:expr, $work:expr) => {{
        $pipeline.current = $stage;
        $pipeline.started = Instant::now();
        $pipeline.cached = false;
        $pipeline.ui.begin($stage);
        let start = Instant::now();
        let result: Result<_> = async { $work }.await;
        let item = Step {
            stage: $stage,
            cached: $pipeline.cached,
            state: if result.is_ok() { "completed" } else { "failed" },
            duration_ms: start.elapsed().as_millis(),
        };
        tracing::debug!(stage=$stage, duration_ms=%item.duration_ms, state=item.state);
        $pipeline.ui.finish(&item);
        $pipeline.steps.push(item);
        result?
    }}
}

#[derive(Default)]
pub struct Request {
    pub tuning: Tuning,
    pub cancel: tokio_util::sync::CancellationToken,
    pub source: String,
    pub path: Option<PathBuf>,
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub overrides: Overrides,
    pub env_file: Option<PathBuf>,
    pub add_env: bool,
    pub no_cache: bool,
    pub all: bool,
    pub fresh: bool,
    pub offline: bool,
    pub services: services::Options,
    pub temporary: bool,
    pub mode: Mode,
}

#[derive(PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Inspect,
    DryRun,
    Launch,
    Init,
}
#[derive(Serialize)]
pub struct Report {
    pub inspect: bool,
    pub branch: Option<String>,
    pub source_cached: bool,
    pub analysis_cached: bool,
    pub origin: Origin,
    pub project: Plan,
    pub missing: Vec<String>,
    pub will_generate: Vec<String>,
    pub provided: Vec<String>,
    pub build_network: &'static str,
    pub runtime_network: &'static str,
    pub warning: &'static str,
}

pub struct Prepared {
    pub report: Report,
    pub snapshot: Snapshot,
    pub more: Vec<PathBuf>,
    pub values: Values,
    pub provisions: Vec<services::Provision>,
    engine: Option<Engine>,
}

fn import(path: &Path) -> Result<Values> {
    ensure!(
        fs::metadata(path)?.len() <= 1024 * 1024,
        "Environment file exceeds 1 MiB"
    );
    let text = fs::read_to_string(path).context("Environment file must be readable UTF-8")?;
    env::dotenv(&text)
}

impl<'a> Pipeline<'a> {
    pub fn new(ui: &'a dyn Interface) -> Self {
        Self {
            ui,
            steps: Vec::new(),
            current: "Validate input",
            capture_failure: false,
            failure_logs: String::new(),
            failure_state: None,
            started: Instant::now(),
            cached: false,
        }
    }
    pub async fn analyze(&mut self, req: &Request) -> Result<Prepared> {
        let (source, env_file) = step!(self, "Validate input", {
            req.services.validate()?;
            ensure!(
                !req.offline || !(req.no_cache || req.fresh),
                "Offline mode conflicts with --fresh or --no-cache"
            );
            if let Some(p) = &req.path {
                policy::relative(p)?;
            }
            if let Some(n) = &req.overrides.name {
                policy::name(n)?;
            }
            ensure!(
                req.branch.is_none() || req.commit.is_none(),
                "Select either a branch or a commit"
            );
            if let Some(b) = &req.branch {
                source::branch(b)?;
            }
            if let Some(c) = &req.commit {
                source::sha(c)?;
            }
            policy::Limits::new(req.overrides.memory, req.overrides.cpu)?;
            if let Some(port) = req.overrides.port {
                policy::port(&port.to_string())?;
            }
            let source = source::parse(&req.source)?;
            if matches!(source, Source::Local(_)) {
                ensure!(
                    req.branch.is_none() && req.commit.is_none(),
                    "--branch and --commit require a GitHub source"
                );
            }
            let file = req
                .env_file
                .as_deref()
                .map(Path::canonicalize)
                .transpose()
                .context("Environment file does not exist")?;
            Ok((source, file))
        });
        let launch = req.mode == Mode::Launch;
        let engine = step!(self, "Check requirements", {
            if !req.offline && matches!(source, Source::GitHub(_)) {
                let version = capsule_runtime::command("git")
                    .arg("--version")
                    .output()
                    .await
                    .context("Install Git for GitHub sources")?;
                ensure!(version.status.success(), "Git is unavailable");
            }
            if launch {
                Ok(Some(Engine::connect().await?.offline(req.offline)))
            } else {
                Ok(None)
            }
        });
        let source = step!(self, "Resolve repository", {
            if let Source::Local(p) = &source
                && let Some(data) = store::root().ok()
            {
                ensure!(
                    !data
                        .ancestors()
                        .filter_map(|path| path.canonicalize().ok())
                        .next()
                        .is_some_and(|parent| parent.starts_with(p))
                        && !data.canonicalize().is_ok_and(|dir| p.starts_with(dir)),
                    policy::Policy("including Capsule's own storage in the source".into())
                );
            }
            Ok(source)
        });
        let (mut snapshot, source_cached, branch) = step!(self, "Create isolated snapshot", {
            let snapshot = cache::snapshot(source, req, env_file.as_deref()).await?;
            self.cached = snapshot.1;
            Ok(snapshot)
        });
        let mut more = vec![];
        let files = step!(self, "Scan project", {
            let sub = if let Some(dir) = &req.path {
                dir.clone()
            } else {
                let choices = detect::candidates(&snapshot.root)?;
                if choices.len() == 1 {
                    choices[0].clone()
                } else {
                    let mut selected = self.ui.select_apps(&snapshot.root, &choices, req.all)?;
                    ensure!(!selected.is_empty(), "Choose an application with --path");
                    let first = selected.remove(0);
                    more = selected;
                    first
                }
            };
            snapshot.select(&sub)?;
            if let Some(expected) = &req.tuning.fingerprint {
                ensure!(
                    cache::fingerprint(&snapshot.root)? == *expected,
                    "Source changed since review. Analyze it again"
                );
            }
            detect::files(&snapshot.root)
        });
        let (mut project, key, analysis_cached) = step!(self, "Detect technology", {
            let key = cache::plan_key(&snapshot, req)?;
            let cached = if req.fresh {
                None
            } else {
                cache::get_plan(&key)
            };
            self.cached = cached.is_some();
            let project = match cached {
                Some(p) => p,
                None => detect::detect(&snapshot.root, &snapshot.fallback, &files, &req.overrides)?,
            };
            Ok((project, key, self.cached))
        });
        let (mut values, provisions) = step!(self, "Analyze environment", {
            if !analysis_cached {
                detect::analyze_env(&mut project, &snapshot.root, &files)?;
                cache::save_plan(&key, &project)?;
            }
            let mut values: Values = project
                .environment
                .iter()
                .filter_map(|(k, v)| v.default.clone().map(|s| (k.clone(), s)))
                .collect();
            if let Some(file) = &env_file {
                for (k, v) in import(file)? {
                    let var = project.environment.entry(k.clone()).or_default();
                    var.sources.insert("--env-file".into());
                    var.classify(&k);
                    values.insert(k, v);
                }
            }
            req.tuning.apply(&mut project, &mut values)?;
            let provisions = services::plan(req, &mut project, &mut values, self.ui)?;
            if launch {
                for (k, v) in &mut project.environment {
                    if (v.generate
                        || (v.required && v.scope == "Runtime" && policy::can_generate(k)))
                        && values.get(k).is_none_or(String::is_empty)
                    {
                        v.state = "Generated".into();
                        values.insert(k.clone(), store::generate());
                    }
                }
            }
            services::update_states(&mut project.environment, &values);
            Ok((values, provisions))
        });
        step!(self, "Validate security policy", {
            if launch
                && !project.runnable
                && matches!(project.language.as_str(), "Docker" | "Node.js" | "Python")
            {
                self.ui.clarify(&mut project)?;
            }
            if let Some(cmd) = &project.start {
                policy::argv(cmd)?;
            }
            if launch {
                ensure!(
                    project.runnable,
                    "No supported launch plan. Use --path, capsule.yaml or a Dockerfile with EXPOSE"
                );
            }
            Ok(())
        });
        if req.add_env {
            step!(
                self,
                "Configure environment",
                self.ui.configure(&mut project.environment, &mut values)
            );
        }
        let report = step!(self, "Generate execution plan", {
            if let Some(raw) = values.get("PORT").filter(|p| !p.is_empty())
                && project.language == "Node.js"
                && project.framework.as_deref() != Some("Vite")
            {
                let port = policy::port(raw).context("PORT must be a valid TCP port")?;
                let fixed = if let Some(raw) = detect::read(&snapshot.root, "capsule.yaml")? {
                    detect::config::Config::parse(&raw)?.start.port
                } else {
                    None
                };
                if let Some(configured) = fixed {
                    if project.environment.get("PORT").is_some_and(|v| {
                        v.default.as_ref() == Some(raw) && !v.sources.contains("--env-file")
                    }) {
                        values.insert("PORT".into(), configured.to_string());
                    } else {
                        ensure!(
                            configured == port,
                            "PORT conflicts with start.port. Change the imported value or the configuration"
                        );
                    }
                } else {
                    project.internal_port = Some(port);
                    project.external_port = req.overrides.port.or(Some(port));
                }
            }
            if launch {
                capsule_runtime::check_port(project.external_port.context("Set start.port")?)?;
            }

            services::update_states(&mut project.environment, &values);
            let will_generate: Vec<_> = project
                .environment
                .iter()
                .filter(|(k, v)| {
                    req.mode == Mode::DryRun
                        && v.state == "Missing"
                        && (v.generate
                            || v.required && v.scope == "Runtime" && policy::can_generate(k))
                })
                .map(|(k, _)| k.clone())
                .collect();
            let missing = env::missing(&project.environment, &values)
                .into_iter()
                .filter(|k| {
                    !will_generate.contains(k)
                        && !project.environment[k].generate
                        && project.environment[k].state != "Managed"
                })
                .collect();
            Ok(Report {
                inspect: req.mode == Mode::Inspect,
                branch,
                source_cached,
                analysis_cached,
                origin: snapshot.origin.clone(),
                project,
                missing,
                will_generate,
                provided: values.keys().cloned().collect(),
                build_network: if req.offline {
                    "Local images only. No build or registry access."
                } else {
                    "Registry pulls and outbound access during build. No runtime values passed."
                },
                runtime_network: "Internal app bridge. A separate python:3.12-alpine TCP relay publishes on 127.0.0.1.",
                warning: "The app can read supplied variables. Docker is not a complete sandbox. Review the source before running.",
            })
        });
        Ok(Prepared {
            more,
            report,
            snapshot,
            values,
            provisions,
            engine,
        })
    }

    pub async fn launch(&mut self, prepared: Prepared, req: &Request) -> Result<Instance> {
        let Prepared {
            more: _,
            report,
            snapshot,
            values,
            provisions,
            engine,
        } = prepared;
        let engine = engine.context("Launch requires a live Docker engine")?;
        let p = &report.project;
        let store = Store::open()?;
        let _lock = store.lock(&p.name)?;
        let mut d = Deployment::new(Uuid::new_v4().to_string(), Uuid::new_v4().to_string(), p)?;
        d.temporary_env = req.temporary;
        d.services = provisions.iter().map(|p| p.service.clone()).collect();
        let redactor =
            capsule_context::Redactor::new(&values.values().cloned().collect::<Vec<_>>());
        let safe = |s: &Option<String>| s.as_deref().map(|s| policy::clean(&redactor.clean(s)));
        let mut i = Instance {
            launch: Some(store::LaunchInfo {
                branch: safe(&report.branch),
                manager: safe(&p.manager),
                build: safe(&p.build),
                start: safe(&p.start),
            }),
            name: p.name.clone(),
            runtime: p.runtime(),
            framework: p.framework.clone(),
            origin: report.origin.clone(),
            created_at: now(),
            started_at: None,
            status: Status::Created,
            config: p.config.then(|| "capsule.yaml".to_owned()),
            environment: p.environment.clone(),
            keys: values.keys().cloned().collect(),
            persisted: false,
            url: d.url(),
            deployment: d,
        };
        step!(self, "Confirm launch", {
            store.available(&p.name)?;
            let missing = env::missing(&p.environment, &values);
            ensure!(
                missing.is_empty(),
                "Missing required variables {}. Use --add-env or --env-file",
                missing.join(", ")
            );
            ensure!(self.ui.approve(&report)?, "Launch cancelled");
            if !req.temporary && !values.is_empty() {
                let persist = || -> Result<()> {
                    store::save_values(&i.deployment.operation, &values)?;
                    for v in &provisions {
                        store::save_values(&v.service.operation, &v.credentials)?;
                    }
                    Ok(())
                };
                match persist() {
                    Ok(()) => i.persisted = true,
                    Err(e) => {
                        store::erase(&i.deployment.operation, &i.keys)?;
                        for s in &i.deployment.services {
                            services::forget_credentials(s)?;
                        }
                        i.deployment.temporary_env = true;
                        if !self.ui.temporary()? {
                            return Err(e);
                        }
                    }
                }
            }
            Ok(())
        });
        let execution = Execution {
            engine: &engine,
            store: &store,
            snapshot: &snapshot,
            plan: p,
            values: &values,
            no_cache: req.no_cache,
            provisions: &provisions,
            options: &req.services,
        };
        let result = tokio::select! {
            biased;
            signal=tokio::signal::ctrl_c()=>{signal?; Err(anyhow::anyhow!("Interrupted by Ctrl+C"))},
            _=req.cancel.cancelled()=>Err(anyhow::anyhow!("Interrupted by Ctrl+C")),
            res=self.deploy(&execution,&mut i)=>res,
        };
        if let Err(e) = result {
            if e.to_string().contains("Ctrl+C") {
                let item = Step {
                    stage: self.current,
                    state: "interrupted",
                    cached: false,
                    duration_ms: self.started.elapsed().as_millis(),
                };
                self.ui.finish(&item);
                self.steps.push(item);
            }
            tracing::info!(instance=%i.deployment.id,stage=self.current,"Releasing resources after unsuccessful launch");
            if self.capture_failure
                && !i.deployment.container_id.is_empty()
                && !e.to_string().contains("Ctrl+C")
            {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    self.failure_logs = engine
                        .logs(&i.deployment, &i.keys)
                        .await
                        .unwrap_or_default();
                    self.failure_state = engine.diagnostics(&i.deployment).await.ok();
                })
                .await;
            }
            let cleanup = engine.cleanup(&i.deployment, true).await;
            for s in &i.deployment.services {
                if !s.container_id.is_empty() && s.volume.is_some() {
                    store.retain(&i.name, s)?;
                }
            }
            if i.persisted {
                store::erase(&i.deployment.operation, &i.keys)?;
                for s in &i.deployment.services {
                    if s.volume.is_none() || s.container_id.is_empty() {
                        services::forget_credentials(s)?;
                    }
                }
                i.persisted = false;
            }
            if let Err(cleanup) = cleanup {
                i.status = Status::Failed;
                store.save(&i)?;
                bail!(
                    "{e}. Cleanup incomplete for {}. {cleanup}. Retry capsule remove {}",
                    i.name,
                    i.name
                );
            }
            store.forget(&i)?;
            return Err(e);
        }
        Ok(i)
    }

    async fn deploy(&mut self, x: &Execution<'_>, i: &mut Instance) -> Result<()> {
        let engine = x.engine;
        let (context, config, relay) = step!(self, "Prepare isolation", {
            x.store.save(i)?;
            let context = x.snapshot.context(x.plan)?;
            i.deployment.fingerprint = cache::fingerprint(&context)?;
            let config = x.snapshot.temp.path().join("client");
            fs::create_dir(&config)?;
            let relay = engine.prepare(&mut i.deployment, &config).await?;
            Ok((context, config, relay))
        });
        x.store.save(i)?;
        for (index, provision) in x.provisions.iter().enumerate() {
            let mut s = provision.service.clone();
            step!(self, s.spec.kind.provider().title, {
                engine
                    .provision(&i.deployment, &mut s, provision.env.clone(), &config)
                    .await?;
                i.deployment.services[index] = s.clone();
                x.store.save(i)
            });
        }
        step!(self, "Build Docker image", {
            i.status = Status::Building;
            x.store.save(i)?;
            engine
                .build(&mut i.deployment, x.plan, &context, &config, x.no_cache)
                .await
        });
        x.store.save(i)?;
        if i.deployment.migration.is_some()
            && !x.options.no_migrations
            && i.deployment.services.iter().any(|s| s.spec.kind.sql())
            && (x.options.migrate || self.ui.migrate(&i.deployment)?)
        {
            step!(self, "Database migrations", {
                i.deployment.migration_status = Some("Running".into());
                x.store.save(i)?;
                engine.migrate(&i.deployment, x.values).await?;
                i.deployment.migration_status = Some("Applied".into());
                x.store.save(i)
            });
        }
        step!(self, "Create container", {
            let cmd = if x.plan.language == "Docker" {
                x.plan.start.as_deref()
            } else {
                None
            };
            engine
                .create(
                    &mut i.deployment,
                    cmd.map(policy::argv).transpose()?,
                    x.values,
                    &relay,
                )
                .await
        });
        step!(self, "Start application", {
            i.status = Status::Starting;
            x.store.save(i)?;
            engine.start(&i.deployment).await
        });
        step!(
            self,
            "Check HTTP readiness",
            engine.ready(&i.deployment).await
        );
        step!(self, "Register instance", {
            i.status = Status::Running;
            i.started_at = Some(now());
            x.store.save(i)
        });
        step!(self, "Resolve application URL", Ok(i.deployment.url()));
        Ok(())
    }
}

struct Execution<'a> {
    engine: &'a Engine,
    store: &'a Store,
    snapshot: &'a Snapshot,
    plan: &'a Plan,
    values: &'a Values,
    no_cache: bool,
    provisions: &'a [services::Provision],
    options: &'a services::Options,
}

pub fn init(prepared: &Prepared, overwrite: bool) -> Result<PathBuf> {
    ensure!(
        prepared.report.origin.repository_url.is_none(),
        "Initialize a local project"
    );
    let path = Path::new(&prepared.report.origin.source)
        .join(&prepared.report.origin.path)
        .join("capsule.yaml");
    let parent = path.parent().context("Invalid project path")?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    use std::io::Write;
    let data = serde_yaml_ng::to_string(&prepared.report.project.template())?;
    tmp.write_all(data.as_bytes())?;
    tmp.flush()?;
    if overwrite {
        tmp.persist(&path)?;
    } else {
        tmp.persist_noclobber(&path)
            .context("capsule.yaml already exists. Confirm replacement interactively")?;
    }
    Ok(path)
}
