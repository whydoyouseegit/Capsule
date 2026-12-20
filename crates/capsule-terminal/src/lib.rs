mod plan;
use anyhow::{Context, Result, bail, ensure};
use capsule_core::{
    Interface, Report, Step,
    doctor::Check,
    store::{Instance, Status},
};
use capsule_detect::{
    Plan,
    env::{Values, Variables, missing},
};
use capsule_security as policy;
use console::{Key, Term, style, truncate_str};
use dialoguer::{Confirm, Input, Password, Select};
use indicatif::{ProgressBar, ProgressStyle};
use std::{
    cell::RefCell,
    io::{self, IsTerminal},
    path::PathBuf,
    time::Duration,
};

const PRIMARY: (u8, u8, u8) = (167, 139, 250);
const GOOD: (u8, u8, u8) = (74, 222, 128);
const WARN: (u8, u8, u8) = (251, 191, 36);
const BAD: (u8, u8, u8) = (248, 113, 113);
const MUTED: (u8, u8, u8) = (139, 139, 139);

pub struct Ui {
    pub json: bool,
    pub quiet: bool,
    pub minimal: bool,
    pub yes: bool,
    pub interactive: bool,
    color: bool,
    ascii: bool,
    verbose: bool,
    pub width: usize,
    spinner: RefCell<Option<ProgressBar>>,
}
impl Ui {
    pub fn new(json: bool, quiet: bool, yes: bool, no_color: bool, verbose: bool) -> Self {
        let tty = io::stdout().is_terminal() && io::stderr().is_terminal();
        let ascii = std::env::var_os("CAPSULE_ASCII").is_some()
            || std::env::var("TERM").as_deref() == Ok("dumb");
        let color = tty && !json && !no_color && std::env::var_os("NO_COLOR").is_none() && !ascii;
        if !color {
            console::set_colors_enabled(false);
            console::set_colors_enabled_stderr(false);
        }
        let interactive =
            tty && io::stdin().is_terminal() && !json && std::env::var_os("CI").is_none();
        Self {
            json,
            quiet,
            minimal: false,
            yes,
            interactive,
            color,
            ascii,
            verbose,
            width: usize::from(Term::stdout().size().1).clamp(34, 110),
            spinner: RefCell::new(None),
        }
    }
    fn paint(&self, s: &str, (r, g, b): (u8, u8, u8)) -> String {
        if self.color {
            style(s).true_color(r, g, b).to_string()
        } else {
            s.into()
        }
    }
    fn symbol<'a>(&self, s: &'a str, fallback: &'a str) -> &'a str {
        if self.ascii { fallback } else { s }
    }
    pub fn message(&self, text: &str) {
        if !self.json && !self.quiet {
            println!("  {text}");
        }
    }
    pub fn warning(&self, text: &str) {
        if !self.json {
            eprintln!("  {} {}", self.paint("!", WARN), policy::clean(text));
        }
    }
    pub fn error(&self, code: &str, stage: &str, message: &str, hint: &str) {
        self.clear();
        eprintln!(
            "\n  {} {}   {}\n  {}\n\n  {}\n",
            self.paint(self.symbol("×", "x"), BAD),
            self.paint(code, BAD),
            policy::clean(stage),
            policy::clean(message),
            hint
        );
    }
    pub fn header(&self) {
        if self.minimal {
            return;
        }
        self.message(&format!(
            "\n  {}  {}",
            self.paint(self.symbol("◈ Capsule", "<> Capsule"), PRIMARY),
            self.paint(concat!("v", env!("CARGO_PKG_VERSION")), MUTED)
        ));
    }
    pub fn home(&self) {
        self.header();
        self.message("From repository to running application.\n");
        for (section, items) in [
            (
                "Get started",
                vec![
                    ("run <source>", "Run an application"),
                    ("inspect <source>", "Analyze a repository"),
                    ("init", "Create configuration"),
                ],
            ),
            (
                "Manage",
                vec![
                    ("ls", "List applications"),
                    ("services", "Manage infrastructure"),
                    ("env", "Manage environment"),
                    ("logs", "Read application logs"),
                    ("doctor", "Check system health"),
                ],
            ),
            (
                "Intelligence",
                vec![
                    ("ai setup", "Connect an optional model"),
                    ("analyze <source>", "Review a project"),
                    ("diagnose <name>", "Investigate an instance"),
                ],
            ),
        ] {
            self.message(section);
            for (cmd, desc) in items {
                let label = format!("cap {cmd}");
                self.message(&format!(
                    "  {} {desc}",
                    self.paint(&format!("{label:<22}"), PRIMARY)
                ));
            }
            self.message("");
        }
        self.message("Example\n\n    cap run github.com/user/project --add-env\n\n  Run cap --help for all commands.\n");
    }
    pub fn field(&self, label: &str, value: &str) {
        self.message(&format!(
            "{} {}",
            self.paint(&format!("{label:<13}"), MUTED),
            policy::clean(value)
        ));
    }
    pub fn instance(&self, i: &Instance) {
        let running = i.status == Status::Running;
        self.message(&format!(
            "\n  {} {:?}",
            self.paint(self.symbol("●", "*"), if running { GOOD } else { WARN }),
            i.status
        ));
        self.field("Name", &i.name);
        if running {
            self.field("Local", &i.url);
        }
        self.field("Runtime", &i.runtime);
        for s in &i.deployment.services {
            self.field(s.spec.kind.provider().title, &s.spec.version);
        }
        if let Some(sha) = &i.origin.commit {
            self.field("Commit", sha);
        }
        if !i.keys.is_empty() {
            self.field(
                "Environment",
                if i.persisted {
                    "OS credential store"
                } else {
                    "Container only"
                },
            );
        }
        self.field("Logs", &format!("capsule logs {}", i.name));
        self.field(
            if running { "Stop" } else { "Start" },
            &format!(
                "capsule {} {}",
                if running { "stop" } else { "start" },
                i.name
            ),
        );
    }
    pub fn table(&self, list: &[Instance]) {
        if list.is_empty() {
            self.message("No instances yet. Run capsule run .");
            return;
        }
        let wide = self.width >= 72;
        let width = (self.width.saturating_sub(if wide { 54 } else { 25 })).clamp(9, 32);
        let row = |name: &str, state: &str, port: &str, runtime: &str| {
            let name = truncate_str(name, width, "~");
            let rest = if wide {
                format!("   {runtime}")
            } else {
                String::new()
            };
            self.message(&format!("{name:<width$}  {state:<10}  {port:<6}{rest}"));
        };
        row("NAME", "STATUS", "PORT", "RUNTIME");
        for i in list {
            row(
                &i.name,
                &format!("{:?}", i.status).to_uppercase(),
                &i.deployment.external_port.to_string(),
                &i.runtime,
            );
        }
    }
    pub fn check(&self, c: &Check) {
        let mark = if c.ok {
            self.paint(self.symbol("✓", "ok"), GOOD)
        } else {
            self.paint("!", WARN)
        };
        self.message(&format!("{mark}  {:<23} {}", c.check, c.detail));
    }
    fn clear(&self) {
        if let Some(pb) = self.spinner.borrow_mut().take() {
            pb.finish_and_clear();
        }
    }
    pub fn confirm(&self, prompt: &str) -> Result<bool> {
        self.clear();
        ensure!(
            self.interactive,
            "Confirmation required. Use --yes for a reviewed launch or run in an interactive terminal"
        );
        Ok(Confirm::new()
            .with_prompt(prompt)
            .default(false)
            .interact()?)
    }
    pub fn keys(&self) -> Option<tokio::sync::mpsc::UnboundedReceiver<char>> {
        if !self.interactive || self.quiet || self.ascii {
            return None;
        }
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        std::thread::spawn(move || {
            let t = Term::stderr();
            loop {
                match t.read_key() {
                    Ok(Key::Char(key)) => {
                        let k = key.to_ascii_lowercase();
                        if tx.send(k).is_err() || k == 'q' {
                            break;
                        }
                    }
                    Ok(_) => continue,
                    Err(_) => break,
                }
            }
        });
        Some(rx)
    }
    pub fn input(&self, key: &str, secret: bool) -> Result<String> {
        ensure!(
            self.interactive,
            "Use an interactive terminal to edit variables"
        );
        if secret {
            Ok(Password::new()
                .with_prompt(key)
                .allow_empty_password(true)
                .interact()?)
        } else {
            Ok(Input::new()
                .with_prompt(key)
                .allow_empty(true)
                .interact_text()?)
        }
    }
}

impl Interface for Ui {
    fn begin(&self, stage: &str) {
        if self.minimal {
            return;
        }
        if !self.interactive || self.quiet {
            return;
        }
        self.clear();
        let pb = ProgressBar::new_spinner();
        let style =
            ProgressStyle::default_spinner().tick_chars(self.symbol("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏ ", "|/-\\ "));
        if let Ok(style) = style.template("  {spinner} {msg}  {elapsed_precise}") {
            pb.set_style(style);
        }
        pb.set_message(stage.to_owned());
        pb.enable_steady_tick(Duration::from_millis(85));
        self.spinner.replace(Some(pb));
    }
    fn finish(&self, step: &Step) {
        self.clear();
        if self.minimal {
            return;
        }
        if capsule_services::ALL
            .iter()
            .any(|k| k.provider().title == step.stage)
            || self.verbose
            || step.state != "completed"
            || matches!(
                step.stage,
                "Create isolated snapshot"
                    | "Detect technology"
                    | "Analyze environment"
                    | "Build Docker image"
                    | "Start application"
                    | "Database migrations"
                    | "Check HTTP readiness"
            )
        {
            let (mark, color) = if step.state == "completed" {
                (self.symbol("✓", "+"), GOOD)
            } else {
                ("x", BAD)
            };
            let label = if self.verbose || step.state != "completed" {
                step.stage.to_owned()
            } else {
                match step.stage {
                    "Create isolated snapshot" if step.cached => "Cached snapshot ready".into(),
                    "Create isolated snapshot" => "Repository ready".into(),
                    "Detect technology" if step.cached => "Analysis restored from cache".into(),
                    "Detect technology" => "Project analyzed".into(),
                    "Analyze environment" => "Environment configured".into(),
                    "Build Docker image" => "Image ready".into(),
                    "Start application" => "Application started".into(),
                    "Check HTTP readiness" => "Health check passed".into(),
                    "Database migrations" => "Migrations applied".into(),
                    provider => format!("{provider} ready"),
                }
            };
            let width = self.width.saturating_sub(16).min(42);
            let elapsed = match step.duration_ms {
                0 => "<1ms".into(),
                ms @ 1..100 => format!("{ms}ms"),
                ms => format!("{:.2}s", ms as f64 / 1000.),
            };
            self.message(&format!(
                "{} {:<width$} {}",
                self.paint(mark, color),
                truncate_str(&label, width, "~"),
                self.paint(&format!("{elapsed:>7}"), MUTED)
            ));
        }
    }
    fn select_apps(
        &self,
        root: &std::path::Path,
        candidates: &[PathBuf],
        all: bool,
    ) -> Result<Vec<PathBuf>> {
        self.clear();
        if !all && !self.interactive {
            return self.choose(candidates).map(|p| vec![p]);
        }
        let mut runnable = vec![];
        let mut labels = vec![];
        for dir in candidates {
            let path = root.join(dir);
            let plan = capsule_detect::files(&path).and_then(|files| {
                capsule_detect::detect(&path, "app", &files, &Default::default())
            });
            let detail = match plan {
                Ok(p) => {
                    if p.runnable {
                        runnable.push(dir.clone());
                    }
                    format!(
                        "{:<14} {}",
                        p.framework.unwrap_or(p.language),
                        p.internal_port.map_or("".into(), |v| v.to_string())
                    )
                }
                Err(_) => "Check configuration".into(),
            };
            labels.push(format!(
                "{:<24} {detail}",
                policy::clean(&dir.display().to_string())
            ));
        }
        if all {
            return Ok(runnable);
        }
        if runnable.len() > 1 {
            labels.push("Run all supported applications".into());
        }
        let selected = Select::new()
            .with_prompt("Multiple applications detected")
            .items(&labels)
            .default(0)
            .interact()?;
        if selected == candidates.len() {
            Ok(runnable)
        } else {
            Ok(vec![candidates[selected].clone()])
        }
    }
    fn choose(&self, candidates: &[PathBuf]) -> Result<PathBuf> {
        self.clear();
        let labels: Vec<_> = candidates
            .iter()
            .map(|p| policy::clean(&p.display().to_string()))
            .collect();
        ensure!(
            self.interactive,
            "Multiple applications found. Use --path with one of {}",
            labels.join(", ")
        );
        let i = Select::new()
            .with_prompt("Select application")
            .items(&labels)
            .default(0)
            .interact()?;
        candidates
            .get(i)
            .cloned()
            .context("Application selection cancelled")
    }
    fn service(
        &self,
        f: &capsule_services::detect::Finding,
        vars: &mut Variables,
        values: &mut Values,
    ) -> Result<Option<capsule_services::Kind>> {
        if !self.interactive {
            return Ok(None);
        }
        self.clear();
        let kind = if let Some(k) = f.kind {
            k
        } else {
            let options = [
                "PostgreSQL",
                "MySQL",
                "MariaDB",
                "MongoDB",
                "Use an existing connection",
            ];
            match Select::new()
                .with_prompt("Database type is ambiguous")
                .items(options)
                .default(4)
                .interact()?
            {
                0 => capsule_services::Kind::Postgres,
                1 => capsule_services::Kind::Mysql,
                2 => capsule_services::Kind::Mariadb,
                3 => capsule_services::Kind::Mongodb,
                _ => {
                    self.configure(vars, values)?;
                    return Ok(None);
                }
            }
        };
        let title = kind.provider().title;
        match Select::new()
            .with_prompt(format!("Configure {title} ({:?})", f.confidence))
            .items([
                "Create managed service",
                "Use existing connection",
                "Configure manually in environment",
                "Skip service",
                "Cancel",
            ])
            .default(0)
            .interact()?
        {
            0 => Ok(Some(kind)),
            1 => {
                self.warning("The isolated network cannot reach public or host databases.");
                let key = match kind {
                    capsule_services::Kind::Redis | capsule_services::Kind::Valkey => "REDIS_URL",
                    capsule_services::Kind::Mongodb => "MONGODB_URI",
                    capsule_services::Kind::Mysql if vars.contains_key("MYSQL_URL") => "MYSQL_URL",
                    _ => "DATABASE_URL",
                };
                let value = self.input(key, true)?;
                ensure!(!value.is_empty(), "A connection URL is required");
                let v = vars.entry(key.into()).or_default();
                v.secret = true;
                v.sources.insert("user".into());
                values.insert(key.into(), value);
                Ok(None)
            }
            2 => {
                self.configure(vars, values)?;
                Ok(None)
            }
            3 => Ok(None),
            _ => bail!("Launch cancelled"),
        }
    }
    fn migrate(&self, d: &capsule_runtime::Deployment) -> Result<bool> {
        if !self.interactive {
            return Ok(false);
        }
        self.clear();
        let Some(m) = &d.migration else {
            return Ok(false);
        };
        self.field(&m.tool, &m.command);
        if let Some(s) = d.services.iter().find(|s| s.spec.kind.sql()) {
            self.field(
                "Target",
                &format!(
                    "Managed {} / {}",
                    s.spec.kind.provider().title,
                    s.spec.database
                ),
            );
        }
        self.confirm("Run database migrations?")
    }
    fn clarify(&self, p: &mut Plan) -> Result<()> {
        self.clear();
        ensure!(
            self.interactive,
            "Ambiguous launch. Set start.command and start.port in capsule.yaml"
        );
        if p.start.is_none() && p.language != "Docker" {
            let cmd = self.input("Container start command", false)?;
            policy::argv(&cmd)?;
            p.start = Some(cmd);
        }
        if p.internal_port.is_none() {
            p.internal_port = Some(policy::port(&self.input("Internal HTTP port", false)?)?);
        }
        p.external_port = p.external_port.or(p.internal_port);
        p.runnable = true;
        Ok(())
    }
    fn configure(&self, vars: &mut Variables, values: &mut Values) -> Result<()> {
        self.clear();
        ensure!(
            self.interactive,
            "--add-env requires a terminal. Use --env-file for automation"
        );
        let term = Term::stderr();
        let mut selected = 0usize;
        loop {
            let mut keys: Vec<_> = vars.keys().cloned().collect();
            keys.extend(["+ Add variable".to_owned(), "Save and continue".to_owned()]);
            let start = selected.saturating_sub(6);
            let visible: Vec<_> = keys.iter().enumerate().skip(start).take(9).collect();
            term.write_line("  Environment configuration")?;
            for &(idx, k) in &visible {
                let desc = vars
                    .get(k)
                    .map(|v| {
                        format!(
                            "{}  {}  {}",
                            v.state,
                            if values.contains_key(k) {
                                "set"
                            } else if v.required {
                                "required"
                            } else {
                                "unset"
                            },
                            v.sources.iter().next().cloned().unwrap_or_default()
                        )
                    })
                    .unwrap_or_default();
                let row = format!(
                    "  {} {k:<22}  {desc}",
                    if idx == selected { ">" } else { " " }
                );
                term.write_line(&truncate_str(&row, self.width - 1, "~"))?;
            }
            term.write_line(&truncate_str(
                "  Up/Down  Enter edit  G generate  D clear  Esc cancel",
                self.width - 1,
                "~",
            ))?;
            let key = term.read_key()?;
            term.clear_last_lines(visible.len() + 2)?;
            let k = &keys[selected];
            match key {
                Key::Escape => bail!("Environment editing cancelled"),
                Key::ArrowUp => selected = (selected + keys.len() - 1) % keys.len(),
                Key::ArrowDown => selected = (selected + 1) % keys.len(),
                Key::Char('d' | 'D' | 'g' | 'G') | Key::Enter
                    if vars.get(k).is_some_and(|v| v.state == "Managed") =>
                {
                    self.warning("Managed binding. Change the service to update it.")
                }
                Key::Char('g' | 'G') if k == "ENCRYPTION_KEY" => {
                    let n = Select::new()
                        .with_prompt("Application encryption key format")
                        .items([
                            "32 bytes, hex",
                            "24 bytes, hex",
                            "16 bytes, hex",
                            "Enter a different format manually",
                        ])
                        .default(3)
                        .interact()?;
                    if let Some(len) = [64usize, 48, 32].get(n) {
                        values.insert(k.clone(), capsule_core::store::generate()[..*len].into());
                        if let Some(v) = vars.get_mut(k) {
                            v.state = "Generated".into();
                        }
                    }
                }
                Key::Char('g' | 'G') if policy::can_generate(k) => {
                    values.insert(k.clone(), capsule_core::store::generate());
                    if let Some(v) = vars.get_mut(k) {
                        v.state = "Generated".into();
                    }
                }
                Key::Char('d' | 'D') => {
                    values.remove(k);
                }
                Key::Enter if selected == keys.len() - 1 => {
                    let missing = missing(vars, values);
                    if missing.is_empty() {
                        break;
                    }
                    self.warning(&format!("Required: {}", missing.join(", ")));
                }
                Key::Enter if selected == keys.len() - 2 => {
                    let key = policy::key(&self.input("Variable name", false)?)?;
                    ensure!(
                        !vars.contains_key(&key),
                        "Variable exists. Select it to edit"
                    );
                    let v = vars.entry(key.clone()).or_default();
                    v.classify(&key);
                    v.sources.insert("user".into());
                    values.insert(key.clone(), self.input(&key, true)?);
                }
                Key::Enter => {
                    let value = self.input(k, vars[k].secret)?;
                    if !value.is_empty() {
                        values.insert(k.clone(), value);
                        if let Some(v) = vars.get_mut(k) {
                            v.state = "Provided".into();
                        }
                    }
                }
                _ => (),
            }
        }
        Ok(())
    }
    fn approve(&self, r: &Report) -> Result<bool> {
        self.clear();
        self.plan(r);
        if self.yes {
            return Ok(true);
        }
        ensure!(
            !self.quiet,
            "Use --yes only after reviewing the plan with --dry-run"
        );
        self.confirm("Build and run this project?")
    }
    fn temporary(&self) -> Result<bool> {
        if !self.interactive {
            return Ok(false);
        }
        self.confirm("Credential storage unavailable. Keep values in Docker only?")
    }
}
