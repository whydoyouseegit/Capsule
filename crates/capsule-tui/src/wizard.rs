use crate::{
    actions::Job,
    app::App,
    forms::{Input, bytes, index},
    theme::Settings,
};
use anyhow::{Context, Result, ensure};
use capsule_core::{Mode, Report, Request, Tuning, services::Options};
use capsule_detect::{Overrides, env::Values};
use capsule_security as policy;
use capsule_services::{ALL, Kind};
use crossterm::event::{KeyCode, KeyEvent};
use std::path::PathBuf;

pub const FIELDS: [&str; 11] = [
    "Instance name",
    "Runtime version",
    "Host port",
    "Memory limit",
    "CPU cores",
    "Start command",
    "Build command",
    "Use AI on failure",
    "Automatic recovery",
    "Open browser",
    "Temporary credentials",
];
#[derive(Copy, Clone, PartialEq, Debug)]
pub enum Page {
    Source,
    Choose,
    Configure,
    Services,
    Environment,
    Review,
    Failed,
}
pub struct Analysis {
    pub report: Report,
    pub fingerprint: String,
    pub files: Vec<String>,
}
pub struct Wizard {
    pub page: Page,
    pub row: usize,
    pub source: String,
    pub path: Option<PathBuf>,
    pub paths: Vec<PathBuf>,
    pub fields: [String; 7],
    pub ai: bool,
    pub recover: bool,
    pub temporary: bool,
    pub browser: bool,
    pub offline: bool,
    pub volatile: Vec<Kind>,
    pub versions: [Option<String>; 6],
    pub analysis: Option<Box<Analysis>>,
    pub values: Values,
    pub error: String,
    pub recent: Vec<(String, String)>,
    pub commit: Option<String>,
}
impl Wizard {
    pub fn new(prefs: &Settings, offline: bool, recent: Vec<(String, String)>) -> Self {
        Self {
            page: Page::Source,
            row: 0,
            source: String::new(),
            path: None,
            paths: vec![],
            fields: [
                String::new(),
                String::new(),
                String::new(),
                prefs.memory.clone(),
                prefs.cpu.clone(),
                String::new(),
                String::new(),
            ],
            ai: false,
            recover: false,
            temporary: false,
            browser: prefs.open_browser && !offline,
            offline,
            versions: Default::default(),
            volatile: vec![],
            analysis: None,
            values: Values::new(),
            error: String::new(),
            recent,
            commit: None,
        }
    }
    pub fn page(&mut self, page: Page) {
        self.page = page;
        self.row = 0
    }
    pub fn request(&self, prefs: &Settings, launch: bool) -> Result<Request> {
        let [name, runtime, port, memory, cpu, start, build] = &self.fields;
        let text = |v: &String| (!v.trim().is_empty()).then(|| v.trim().to_owned());
        let explicit = self
            .versions
            .iter()
            .enumerate()
            .filter_map(|(i, v)| v.as_ref().map(|v| format!("{}:{v}", ALL[i].name())))
            .collect();
        let mut req = Request {
            source: self.source.clone(),
            commit: self.commit.clone(),
            path: self.path.clone(),
            offline: self.offline,
            temporary: self.temporary,
            no_cache: prefs.no_cache && !self.offline,
            mode: if launch { Mode::Launch } else { Mode::DryRun },
            overrides: Overrides {
                name: text(name),
                port: text(port).as_deref().map(policy::port).transpose()?,
                memory: text(memory).as_deref().map(policy::memory).transpose()?,
                cpu: text(cpu).as_deref().map(policy::cpu).transpose()?,
            },
            services: Options {
                explicit,
                no_migrations: true,
                ..Options::default()
            },
            tuning: Tuning {
                runtime: text(runtime),
                start: text(start),
                build: text(build),
                values: self.values.clone(),
                timeout: prefs.timeout,
                volatile: self.volatile.clone(),
                fingerprint: None,
            },
            ..Request::default()
        };
        if launch {
            let a = self.analysis.as_ref().context("Review the plan")?;
            ensure!(
                a.report.project.runnable || self.ai,
                "No runnable plan. Check commands or use AI assistance."
            );
            ensure!(
                a.report.missing.is_empty(),
                "Supply required variables first"
            );
            req.tuning.fingerprint = Some(a.fingerprint.clone());
            if a.report.origin.repository_url.is_some() {
                req.commit = a.report.origin.commit.clone()
            }
        }
        Ok(req)
    }
    pub fn seed(&mut self, a: Box<Analysis>, page: Page) {
        if page == Page::Configure {
            for s in &a.report.project.configured {
                self.versions[s.kind as usize] = Some(s.version.clone());
            }
        }
        self.analysis = Some(a);
        self.page(page)
    }
    pub fn keys(&self) -> Vec<String> {
        let mut keys = std::collections::BTreeSet::new();
        if let Some(a) = &self.analysis {
            keys.extend(a.report.project.environment.keys().cloned())
        }
        keys.extend(self.values.keys().cloned());
        keys.into_iter().collect()
    }
    pub fn rows(&self) -> Vec<String> {
        let plan = self.analysis.as_ref().map(|a| &a.report.project);
        let bool_text = |v: bool| if v { "Enabled" } else { "Off" };
        match self.page {
            Page::Source => std::iter::once(if self.source.is_empty() {
                "Enter a directory or GitHub repository".into()
            } else {
                format!("Edit   {}", self.source)
            })
            .chain(self.recent.iter().map(|(repo, sha)| {
                format!(
                    "{:10} {repo}  {}",
                    if sha.is_empty() { "Recent" } else { "Cached" },
                    sha.chars().take(8).collect::<String>()
                )
            }))
            .collect(),
            Page::Choose => self.paths.iter().map(|p| p.display().to_string()).collect(),
            Page::Configure => FIELDS
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let value = match i {
                        7 => bool_text(self.ai).into(),
                        8 => bool_text(self.recover).into(),
                        9 => bool_text(self.browser).into(),
                        10 => bool_text(self.temporary).into(),
                        _ if !self.fields[i].is_empty() => self.fields[i].clone(),
                        _ => plan
                            .and_then(|p| match i {
                                0 => Some(p.name.clone()),
                                1 => p.version.clone(),
                                2 => p.external_port.map(|v| v.to_string()),
                                3 => p.limits.as_ref().map(|v| bytes(Some(v.memory))),
                                4 => p.limits.as_ref().map(|v| v.cpu.to_string()),
                                5 => p.start.clone(),
                                6 => p.build.clone(),
                                _ => None,
                            })
                            .unwrap_or_else(|| "Auto".into()),
                    };
                    format!("{k:24} {value}")
                })
                .collect(),
            Page::Services => ALL
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let v = self.versions[i].as_deref();
                    let confidence = plan
                        .and_then(|p| p.infrastructure.iter().find(|f| f.kind == Some(*k)))
                        .map(|f| format!("{:?}", f.confidence))
                        .unwrap_or_default();
                    let cfg = plan.and_then(|p| p.configured.iter().find(|s| s.kind == *k));
                    let storage = if self.volatile.contains(k) || cfg.is_some_and(|s| !s.persistent)
                    {
                        "temporary"
                    } else {
                        "persistent"
                    };
                    format!(
                        "{} {:13} {:8} {:12} {}",
                        if v.is_some() { "[x]" } else { "[ ]" },
                        k.provider().title,
                        v.unwrap_or("-"),
                        if v.is_some() { storage } else { "external / -" },
                        confidence
                    )
                })
                .collect(),
            Page::Environment => self
                .keys()
                .into_iter()
                .map(|k| {
                    let v = plan.and_then(|p| p.environment.get(&k));
                    let state = if self.values.contains_key(&k) {
                        "Supplied  ********"
                    } else if self
                        .analysis
                        .as_ref()
                        .is_some_and(|a| a.report.will_generate.contains(&k))
                    {
                        "Generate on launch"
                    } else {
                        v.map(|v| v.state.as_str()).unwrap_or("Missing")
                    };
                    format!(
                        "{k:30} {:10} {state}",
                        if v.is_some_and(|v| v.required) {
                            "Required"
                        } else {
                            "Optional"
                        }
                    )
                })
                .collect(),
            Page::Review => self
                .analysis
                .as_ref()
                .map(|a| review(a, self.ai, self.recover, self.temporary))
                .unwrap_or_default(),
            Page::Failed => vec![self.error.clone(), "Original project unchanged.".into()],
        }
    }
    pub fn hint(&self) -> (&'static str, &'static str) {
        match self.page {
            Page::Source => ("01   Source", "Enter  Select or edit     Esc  Close"),
            Page::Choose => ("02   Select application", "Enter  Select     Esc  Back"),
            Page::Configure => (
                "03   Configuration",
                "Enter  Edit or toggle    Tab  Services    Esc  Back",
            ),
            Page::Services => (
                "04   Services",
                "Space  Toggle    V  Version    P  Storage    Tab  Environment",
            ),
            Page::Environment => (
                "05   Environment",
                "Enter  Edit    N  New    I  Import    G  Generate    Tab  Review",
            ),
            Page::Review => (
                "06   Review",
                "Up/Down  Scroll    Y  Confirm launch    Esc  Back",
            ),
            Page::Failed => (
                "Launch stopped",
                "R  Retry   E  Edit   D  Diagnose   L  Stages   A  Ask AI   Esc  Close",
            ),
        }
    }
}
pub(crate) fn review(a: &Analysis, ai: bool, recover: bool, temporary: bool) -> Vec<String> {
    let r = &a.report;
    let p = &r.project;
    let mut lines = vec![
        format!("Source        {}  /  {}", r.origin.source, r.origin.path),
        format!(
            "Revision      {}",
            r.origin.commit.as_deref().unwrap_or("Working tree")
        ),
        format!(
            "Application   {}   {}   {}",
            p.name,
            p.runtime(),
            p.framework.as_deref().unwrap_or("")
        ),
        format!(
            "Loopback      127.0.0.1:{} -> {}",
            p.external_port
                .map(|v| v.to_string())
                .unwrap_or_else(|| "unknown".into()),
            p.internal_port
                .map(|v| v.to_string())
                .unwrap_or_else(|| "unknown".into())
        ),
    ];
    if let Some(l) = &p.limits {
        lines.push(format!(
            "Limits        {} CPU   {}   {} PIDs",
            l.cpu,
            bytes(Some(l.memory)),
            l.pids
        ))
    }
    for (name, value) in [
        ("Install", &p.install),
        ("Build", &p.build),
        ("Start", &p.start),
    ] {
        if let Some(v) = value {
            lines.push(format!("{name:14}{v}"))
        }
    }
    for s in &p.managed {
        lines.push(format!(
            "Managed       {} {}   {} storage",
            s.kind.provider().title,
            s.version,
            if s.persistent {
                "persistent"
            } else {
                "temporary"
            }
        ))
    }
    for (k, v) in &p.environment {
        lines.push(format!(
            "{k:26} {}   {}",
            v.requirement,
            if r.will_generate.contains(k) {
                "Generate"
            } else {
                &v.state
            }
        ))
    }
    if !r.missing.is_empty() {
        lines.push(format!("Missing       {}", r.missing.join(", ")))
    }
    lines.extend([
        r.build_network.to_owned(),
        r.runtime_network.to_owned(),
        r.warning.to_owned(),
        if temporary {
            "Credentials   Temporary. No vault backup. Docker keeps the container environment."
                .into()
        } else {
            "Credentials   Store supplied values in the OS vault.".into()
        },
        format!(
            "AI            {}    Auto-fix  {recover}",
            if ai {
                "Review context separately"
            } else {
                "Off"
            }
        ),
    ]);
    lines.extend(p.warnings.clone());
    lines.push(format!("Snapshot      {} files", a.files.len()));
    lines.extend(a.files.iter().take(200).cloned());
    if a.files.len() > 200 {
        lines.push(format!("{} more files", a.files.len() - 200));
    }
    lines
}

impl App {
    pub fn begin_wizard(&mut self) {
        let mut recent = self.catalog.clone();
        for i in self.data.instances.iter().take(30) {
            if !recent.iter().any(|(s, _)| s == &i.origin.source) {
                recent.push((i.origin.source.clone(), String::new()))
            }
        }
        self.wizard = Some(Wizard::new(&self.prefs, self.options.offline, recent));
    }
    pub fn scan(&mut self, page: Page) -> Result<()> {
        let w = self.wizard.as_ref().context("No launch in progress")?;
        self.queue(Job::Scan(Box::new(w.request(&self.prefs, false)?), page))
    }
    pub fn wizard_key(&mut self, k: KeyEvent) -> Result<()> {
        let w = self.wizard.as_mut().context("Start a project first")?;
        let row = w.row;
        let code = k.code;
        let n = match w.page {
            Page::Source => w.recent.len() + 1,
            Page::Choose => w.paths.len(),
            Page::Configure => FIELDS.len(),
            Page::Services => 6,
            Page::Environment => w.keys().len(),
            Page::Review => w.rows().len(),
            Page::Failed => 0,
        };
        match code {
            KeyCode::Up => w.row = index(row, -1, n),
            KeyCode::Down => w.row = index(row, 1, n),
            KeyCode::BackTab | KeyCode::Esc => match w.page {
                Page::Source | Page::Failed => self.wizard = None,
                Page::Choose => w.page(Page::Source),
                Page::Configure => w.page(if w.paths.is_empty() {
                    Page::Source
                } else {
                    Page::Choose
                }),
                Page::Services => w.page(Page::Configure),
                Page::Environment => w.page(Page::Services),
                Page::Review => w.page(Page::Environment),
            },
            _ => match w.page {
                Page::Source if code == KeyCode::Enter => {
                    if row == 0 {
                        let s = w.source.clone();
                        self.input(Input::Source, s)
                    } else if let Some((repo, sha)) = w.recent.get(row - 1).cloned() {
                        self.source(repo, Some(sha))?
                    }
                }
                Page::Choose if code == KeyCode::Enter => {
                    let next = w.paths.get(row).cloned();
                    if w.path != next {
                        let paths = std::mem::take(&mut w.paths);
                        let mut replacement =
                            Wizard::new(&self.prefs, w.offline, std::mem::take(&mut w.recent));
                        replacement.source = w.source.clone();
                        replacement.commit = w.commit.clone();
                        replacement.paths = paths;
                        *w = replacement;
                    }
                    w.path = next;
                    self.scan(Page::Configure)?
                }
                Page::Configure => match code {
                    KeyCode::Enter if row < 7 => {
                        let v = w.fields[row].clone();
                        self.input(Input::Field(row), v)
                    }
                    KeyCode::Enter | KeyCode::Char(' ') => match row {
                        7 => {
                            w.ai = !w.ai;
                            w.recover &= w.ai
                        }
                        8 => {
                            w.recover = !w.recover;
                            w.ai |= w.recover
                        }
                        9 => {
                            ensure!(!w.offline, "Browser disabled in offline mode");
                            w.browser = !w.browser
                        }
                        10 => w.temporary = !w.temporary,
                        _ => {}
                    },
                    KeyCode::Tab => w.page(Page::Services),
                    _ => {}
                },
                Page::Services => {
                    let kind = ALL[row];
                    let versions = kind.provider().versions;
                    let configured = w.analysis.as_ref().is_some_and(|a| {
                        a.report.project.configured.iter().any(|s| s.kind == kind)
                    });
                    match code {
                        KeyCode::Char(' ') | KeyCode::Enter => {
                            ensure!(!configured, "Configured by capsule.yaml or Compose");
                            w.versions[row] = if w.versions[row].is_some() {
                                None
                            } else {
                                Some(versions[0].into())
                            }
                        }
                        KeyCode::Char('v') => {
                            let i = versions
                                .iter()
                                .position(|v| Some(*v) == w.versions[row].as_deref())
                                .map_or(0, |i| (i + 1) % versions.len());
                            w.versions[row] = Some(versions[i].into());
                        }
                        KeyCode::Char('p') => {
                            ensure!(!configured, "Storage is defined by the project");
                            if w.volatile.contains(&kind) {
                                w.volatile.retain(|v| *v != kind)
                            } else {
                                w.volatile.push(kind)
                            }
                        }
                        KeyCode::Tab => self.scan(Page::Environment)?,
                        _ => {}
                    }
                }
                Page::Environment => match code {
                    KeyCode::Char('n') => self.input(Input::WizardKey, String::new()),
                    KeyCode::Char('i') => self.input(Input::Import, String::new()),
                    KeyCode::Tab => self.scan(Page::Review)?,
                    _ => {
                        if let Some(key) = w.keys().get(row).cloned() {
                            ensure!(
                                !w.analysis.as_ref().is_some_and(|a| a
                                    .report
                                    .project
                                    .environment
                                    .get(&key)
                                    .is_some_and(|v| v.state == "Managed")),
                                "Managed by a service"
                            );
                            match code {
                                KeyCode::Enter => {
                                    self.input(Input::WizardValue(key), String::new())
                                }
                                KeyCode::Char('g') => {
                                    ensure!(
                                        policy::can_generate(&key),
                                        "Supply this value yourself"
                                    );
                                    w.values.insert(key, capsule_core::store::generate());
                                }
                                KeyCode::Delete => {
                                    w.values.remove(&key);
                                }
                                _ => {}
                            }
                        }
                    }
                },
                Page::Review if code == KeyCode::Char('y') && k.modifiers.is_empty() => {
                    let req = Box::new(w.request(&self.prefs, true)?);
                    let job = if w.ai {
                        Job::Assisted(req, w.recover, w.browser)
                    } else {
                        Job::Launch(req, w.browser)
                    };
                    self.queue(job)?;
                    if self.screen == crate::app::Screen::Home {
                        self.home.pending = self.wizard.take();
                    }
                }
                Page::Failed => match code {
                    KeyCode::Char('r') => self.scan(Page::Review)?,
                    KeyCode::Char('e') => w.page(Page::Configure),
                    KeyCode::Char('d') => self.queue(Job::Doctor)?,
                    KeyCode::Char('l') => self.view("Launch stages", self.stages.clone()),
                    KeyCode::Char('a') => {
                        self.name = w.analysis.as_ref().map(|a| a.report.project.name.clone());
                        self.wizard = None;
                        self.enter(crate::app::Screen::Intelligence)
                    }
                    _ => {}
                },
                _ => {}
            },
        }
        Ok(())
    }
    pub fn source(&mut self, repo: String, sha: Option<String>) -> Result<()> {
        let offline = self.options.offline || sha.as_ref().is_some_and(|s| !s.is_empty());
        let w = self.wizard.as_mut().context("Start a project first")?;
        if w.source != repo || w.commit != sha.clone().filter(|v| !v.is_empty()) {
            let recent = std::mem::take(&mut w.recent);
            *w = Wizard::new(&self.prefs, offline, recent);
        }
        w.source = repo;
        w.commit = sha.filter(|v| !v.is_empty());
        self.scan(Page::Configure)
    }
}
