mod args;
mod automation;
mod center;
mod intelligence;
mod project_tests;

use anyhow::{Context, Result, bail, ensure};
use args::{Cli, Cmd, Config, Env};
use capsule_core::{
    Interface, Mode, Pipeline, Request, doctor,
    management::{self, Action},
    store::{self, Instance, Status, Store},
};
use capsule_runtime::Engine;
use capsule_security as policy;
use capsule_terminal::Ui;
use clap::{Parser, error::ErrorKind};
use serde::Serialize;
use serde_json::{Value, json};
use std::{process::ExitCode, time::Duration};

#[tokio::main]
pub async fn entry() -> ExitCode {
    let wants_json = std::env::args_os().any(|a| a == "--json");
    let cli = match Cli::try_parse() {
        Ok(v) => v,
        Err(e) => {
            let success = matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion);
            if wants_json {
                if success {
                    println!("{}", json!({"ok":true,"result":e.to_string()}));
                } else {
                    println!(
                        "{}",
                        json!({"ok":false,"error":{"code":"E_INPUT","stage":"Parse arguments","message":e.to_string(),"hint":"Run capsule --help"}})
                    );
                }
            } else {
                let _ = e.print();
            }
            return ExitCode::from(if success { 0 } else { 2 });
        }
    };
    let mut ui = Ui::new(
        cli.json,
        cli.quiet,
        cli.yes,
        cli.no_color,
        cli.verbose || cli.output == "detailed",
    );
    ui.minimal = cli.output == "minimal";
    let start = std::time::Instant::now();
    if cli.verbose && !cli.json {
        let _ = tracing_subscriber::fmt()
            .without_time()
            .with_writer(std::io::stderr)
            .with_ansi(false)
            .with_max_level(tracing_subscriber::filter::LevelFilter::INFO)
            .try_init();
    }
    let mut pipe = Pipeline::new(&ui);
    let raw = cli.command.is_none()
        || matches!(
            &cli.command,
            Some(
                Cmd::Completions { .. }
                    | Cmd::Logs(_)
                    | Cmd::Config {
                        action: Some(Config::Path)
                    }
            )
        );
    let result = Box::pin(run(cli, &ui, &mut pipe)).await;
    let elapsed = start.elapsed().as_millis();
    if !ui.json && !ui.minimal && !raw && result.is_ok() {
        ui.message(&format!("\n  Finished in {elapsed}ms"));
    }
    match result {
        Ok((data, ok)) => {
            let mut exit = if ok { 0 } else { 1 };
            if ui.json {
                let mut envelope =
                    json!({"ok":ok,"result":data,"duration_ms":elapsed,"stages":pipe.steps});
                if !ok && let Some(f) = data.get("failure") {
                    exit = f["exit_status"]
                        .as_u64()
                        .and_then(|v| u8::try_from(v).ok())
                        .unwrap_or(1);
                    envelope["error"] = json!({"code":f["code"],"stage":pipe.current,"message":f["stopped"],"hint":f["hint"]});
                }
                println!("{envelope}");
            }
            ExitCode::from(exit)
        }
        Err(e) => {
            let stage = pipe.current;
            let info = policy::clean(&e.to_string());
            let (code, exit, hint) = error_info(&e, stage);
            if ui.json {
                println!(
                    "{}",
                    json!({"ok":false,"error":{"code":code,"stage":stage,"message":info,"hint":hint},"duration_ms":elapsed,"stages":pipe.steps})
                );
            } else {
                ui.error(code, stage, &info, hint);
            }
            ExitCode::from(exit)
        }
    }
}

fn error_info(err: &anyhow::Error, stage: &str) -> (&'static str, u8, &'static str) {
    let message = err.to_string();
    if message.contains("Ctrl+C") {
        return (
            "E_INTERRUPTED",
            130,
            "Run capsule list to check local state.",
        );
    }
    if err.is::<policy::Policy>() {
        return (
            "E_POLICY",
            3,
            "Review the source and supported policy in SECURITY.md. Approval cannot override it.",
        );
    }
    if message.contains("cancelled") {
        return ("E_CANCELLED", 1, "Run the command again when ready.");
    }
    if message.contains("Docker Engine") || message.contains("Docker CLI") {
        return (
            "E_DOCKER",
            4,
            "Run capsule doctor and check Docker Desktop or the local socket.",
        );
    }
    if message.contains("Local port") {
        return ("E_PORT", 5, "Choose a free loopback port with --port.");
    }
    if stage == "Database migrations" {
        return (
            "E_MIGRATION",
            9,
            "Review the migration command and managed database.",
        );
    }
    if stage == "Manage services"
        || capsule_services::ALL
            .iter()
            .any(|k| k.provider().title == stage)
    {
        return (
            "E_SERVICE",
            10,
            "Check service status, logs, storage and image availability.",
        );
    }
    if stage == "Intelligence" {
        return (
            "E_AI",
            11,
            "Run cap ai status or cap ai setup. Check provider access and usage limits.",
        );
    }
    if stage == "Patch review" {
        return (
            "E_PATCH",
            12,
            "Review the patch and current files. Request a fresh proposal if they changed.",
        );
    }
    match stage {
        "Command Center" => (
            "E_INPUT",
            2,
            "Use an interactive console for cap ui. Try cap ls --json or cap inspect SOURCE for scripts.",
        ),
        "Theme" => (
            "E_INPUT",
            2,
            "Run cap theme list or check the TOML file under cap theme path.",
        ),
        "Validate input" | "Resolve repository" => (
            "E_SOURCE",
            2,
            "Use an existing project directory or a public GitHub owner/repository.",
        ),
        "Create isolated snapshot" | "Scan project" => (
            "E_SNAPSHOT",
            5,
            "Check the source, Git revision, permissions and --path.",
        ),
        "Detect technology" | "Generate execution plan" | "Validate security policy" => (
            "E_DETECT",
            5,
            "Review the project manifests or use capsule init.",
        ),
        "Analyze environment" | "Configure environment" | "Manage environment" => (
            "E_ENV",
            6,
            "Check variable names, required values and credential storage.",
        ),
        "Confirm launch" if message.contains("variables") => {
            ("E_ENV", 6, "Run again with --add-env or --env-file.")
        }
        "Build Docker image" => (
            "E_BUILD",
            7,
            "Review the dependency lock file, Dockerfile and registry access.",
        ),
        "Check HTTP readiness" => (
            "E_READY",
            8,
            "Review start.command, start.port and application dependencies.",
        ),
        "Confirm launch" => (
            "E_CONFIRM",
            2,
            "Review the plan and use --yes for unattended launches.",
        ),
        _ => (
            "E_OPERATION",
            1,
            "Run capsule doctor and check capsule list for instance state.",
        ),
    }
}

fn ok(data: impl Serialize) -> Result<(Value, bool)> {
    Ok((serde_json::to_value(data)?, true))
}

async fn run(cli: Cli, ui: &Ui, pipe: &mut Pipeline<'_>) -> Result<(Value, bool)> {
    let mut ai = cli.intelligence;
    ai.local_only |= cli.offline;
    let Some(command) = cli.command else {
        if ui.interactive
            && !cli.classic
            && !cli.quiet
            && !cli.yes
            && std::env::var("TERM").as_deref() != Ok("dumb")
            && !capsule_tui::theme::Settings::read().is_ok_and(|s| s.classic)
        {
            pipe.current = "Interactive session";
            center::open(
                ui,
                capsule_tui::Options {
                    offline: cli.offline,
                    no_color: cli.no_color,
                    ..Default::default()
                },
            )?;
            return ok(());
        }
        ui.home();
        return ok(
            json!({"name":"Capsule","version":env!("CARGO_PKG_VERSION"),"description":"From repository to running application. One command."}),
        );
    };
    ensure!(!cli.classic, "Use --classic without a subcommand");
    if !matches!(
        &command,
        Cmd::Config {
            action: Some(Config::Path)
        } | Cmd::Ui { .. }
            | Cmd::Theme { .. }
            | Cmd::Logs(_)
            | Cmd::Completions { .. }
    ) {
        ui.header();
    }
    intelligence::validate(&command, &ai)?;
    match command {
        Cmd::Ui {
            instance,
            screen,
            theme,
            no_animation,
            no_mouse,
        } => {
            pipe.current = "Command Center";
            center::open(
                ui,
                capsule_tui::Options {
                    instance,
                    screen,
                    theme,
                    no_animation,
                    no_mouse,
                    no_color: cli.no_color,
                    offline: cli.offline,
                    ..Default::default()
                },
            )?;
            ok(())
        }
        Cmd::Theme { action } => {
            pipe.current = "Theme";
            center::theme(ui, action, cli.no_color)
        }
        Cmd::Test {
            instance,
            list,
            watch,
        } => {
            Box::pin(project_tests::run(
                ui,
                pipe,
                &instance,
                list,
                watch,
                cli.offline,
            ))
            .await
        }
        Cmd::Ai { action } => Box::pin(intelligence::admin(ui, pipe, &ai, action)).await,
        Cmd::Analyze(a) | Cmd::ExplainProject(a) => {
            let mut req = a.selection.request();
            req.fresh = cli.fresh;
            req.offline = cli.offline;
            Box::pin(intelligence::analyze_project(
                ui,
                pipe,
                &ai,
                &req,
                a.output_file,
            ))
            .await
        }
        Cmd::Patch { action } => Box::pin(intelligence::patch(ui, pipe, action, cli.offline)).await,
        Cmd::Patches(t) => intelligence::patches(ui, &t.name),
        Cmd::Ask { .. } | Cmd::Chat(_) | Cmd::Fix(_) | Cmd::Diagnose(_) => {
            Box::pin(intelligence::instance(ui, pipe, &ai, command, cli.offline)).await
        }
        Cmd::Run(r) => {
            let center = r.ui;
            if center {
                pipe.current = "Command Center";
                ensure!(
                    !ai.patch_only,
                    "--ui requires a live launch without --patch-only"
                );
                center::interactive(ui)?;
            }
            let (open, detach, ephemeral) = (r.open, r.detach || ui.json || center, r.ephemeral);
            let mut req = r.request();
            req.fresh = cli.fresh;
            req.no_cache = cli.no_cache;
            req.offline = cli.offline;
            if ai.ai {
                let result = Box::pin(intelligence::launch(
                    ui, pipe, &ai, &mut req, open, detach, ephemeral,
                ))
                .await?;
                if center && result.1 {
                    let name = result.0["name"].as_str().map(str::to_owned);
                    center::after_launch(ui, name, cli.offline, cli.no_color)?;
                }
                return Ok(result);
            }
            let prepared = analyze(pipe, &req).await?;
            if !prepared.more.is_empty() {
                ensure!(
                    !ephemeral && req.overrides.port.is_none() && req.overrides.name.is_none(),
                    "Run all requires independent names and ports without --ephemeral"
                );
                let more = prepared.more.clone();
                let mut prepared_list = vec![prepared];
                for path in more {
                    req.path = Some(path);
                    prepared_list.push(analyze(pipe, &req).await?);
                }
                let mut names = std::collections::BTreeSet::new();
                let mut ports = std::collections::BTreeSet::new();
                for p in &mut prepared_list {
                    let plan = &mut p.report.project;
                    ensure!(
                        names.insert(plan.name.to_lowercase()),
                        "Duplicate application names. Set distinct names in capsule.yaml"
                    );
                    if let Some(port) = &mut plan.external_port {
                        while !ports.insert(*port)
                            || req.mode == Mode::Launch
                                && capsule_runtime::check_port(*port).is_err()
                        {
                            *port = port.checked_add(1).context("No available port")?;
                        }
                    }
                }
                if req.mode == Mode::DryRun {
                    let mut reports = vec![];
                    for p in prepared_list {
                        ui.plan(&p.report);
                        reports.push(p.report);
                    }
                    return ok(reports);
                }
                let mut instances = vec![];
                for p in prepared_list {
                    let i = Box::pin(pipe.launch(p, &req)).await?;
                    ui.instance(&i);
                    if open {
                        let _ = open::that_detached(&i.url);
                    }
                    instances.push(i);
                }
                if !detach {
                    ui.message("Press Ctrl+C to stop the group.");
                    tokio::signal::ctrl_c().await?;
                    let store = Store::open()?;
                    let engine = Engine::connect().await?;
                    for i in &instances {
                        management::change_owned(
                            &store,
                            &engine,
                            &i.name,
                            Action::Stop,
                            Some(&i.deployment.id),
                        )
                        .await?;
                    }
                }
                return ok(instances);
            }
            if req.mode == Mode::DryRun {
                ui.plan(&prepared.report);
                return ok(prepared.report);
            }
            let instance = Box::pin(pipe.launch(prepared, &req)).await?;
            ui.instance(&instance);
            if ui.quiet && !ui.json {
                println!("{}", instance.url);
            }
            if open && open::that_detached(&instance.url).is_err() {
                ui.warning("Browser launch failed. Open the local URL manually");
            }
            if !detach {
                pipe.current = "Monitor application";
                Box::pin(monitor(ui, &instance, ephemeral)).await?;
            }
            if center {
                center::after_launch(ui, Some(instance.name.clone()), cli.offline, cli.no_color)?;
            }
            ok(instance)
        }
        Cmd::Inspect(s) => {
            let mut req = s.request();
            req.offline = cli.offline;
            req.fresh = cli.fresh;
            if ai.ai {
                return Box::pin(intelligence::analyze_project(ui, pipe, &ai, &req, None)).await;
            }
            let p = analyze(pipe, &req).await?;
            ui.plan(&p.report);
            ok(p.report)
        }
        Cmd::Init { path } => {
            let req = Request {
                source: ".".into(),
                mode: Mode::Init,
                path,
                ..Request::default()
            };
            if ai.ai {
                return Box::pin(intelligence::init(ui, pipe, &ai, &req)).await;
            }
            let p = analyze(pipe, &req).await?;
            pipe.current = "Write capsule.yaml";
            let existing = p.report.project.config;
            if existing {
                ensure!(
                    ui.interactive && ui.confirm("Replace existing capsule.yaml?")?,
                    "Existing capsule.yaml preserved. Overwrite requires interactive confirmation"
                );
            }
            let path = capsule_core::init(&p, existing)?;
            ui.field("Created", &path.display().to_string());
            ok(json!({"path":path}))
        }
        Cmd::Config { action } => {
            pipe.current = "Read local settings";
            if let Some(Config::Icons { mode }) = action {
                return center::icons(ui, mode);
            }
            let path = store::root()?;
            if matches!(action, Some(Config::Path)) {
                if !ui.json {
                    println!("{}", path.display());
                }
                return ok(path);
            }
            let limits = policy::Limits::new(None, None)?;
            ui.field("Data", &path.display().to_string());
            ui.field("Database", "instances.sqlite3");
            ui.field("Project", "capsule.yaml");
            ui.field(
                "Limits",
                &format!(
                    "{} CPU, {} MiB, {} PIDs",
                    limits.cpu,
                    limits.memory >> 20,
                    limits.pids
                ),
            );
            ok(
                json!({"data":path,"database":path.join("instances.sqlite3"),"project":"capsule.yaml","defaults":limits}),
            )
        }
        Cmd::Doctor => {
            pipe.current = "Diagnose environment";
            let checks = doctor::doctor().await;
            for c in &checks {
                ui.check(c);
            }
            let healthy = checks.iter().all(|c| c.ok || !c.required);
            if checks.iter().all(|c| c.ok) {
                ui.message("\n  All checks passed.");
            } else if healthy {
                ui.message("\n  Required checks passed. Optional tools need attention.");
            } else {
                ui.warning("Local launch requirements are incomplete");
            }
            if ai.ai {
                return Box::pin(intelligence::doctor(ui, pipe, &ai, json!(checks), healthy)).await;
            }
            Ok((json!(checks), healthy))
        }
        Cmd::List | Cmd::Status(_) | Cmd::Stats => {
            pipe.current = "Synchronize instances";
            let store = Store::open()?;
            let engine = if store.all()?.is_empty() {
                None
            } else {
                Engine::connect().await.ok()
            };
            let list = store.sync(engine.as_ref()).await?;
            if !list.is_empty() && engine.is_none() {
                ui.warning("Docker unavailable. Current state is unknown.");
            }
            match command {
                Cmd::Status(t) => {
                    let i = list
                        .iter()
                        .find(|i| i.name.eq_ignore_ascii_case(&t.name))
                        .context("Instance not found. Run capsule list")?;
                    ui.instance(i);
                    ok(i)
                }
                Cmd::Stats => {
                    let mut data = vec![];
                    if !list.is_empty() {
                        let engine = engine.context("Docker Engine unavailable")?;
                        for i in list.iter().filter(|i| i.status == Status::Running) {
                            let stats = engine.stats(&i.deployment).await?;
                            ui.field(
                                &i.name,
                                &format!(
                                    "CPU {}  RAM {}  PIDs {}",
                                    stats["CPUPerc"].as_str().unwrap_or("?"),
                                    stats["MemUsage"].as_str().unwrap_or("?"),
                                    stats["PIDs"].as_str().unwrap_or("?")
                                ),
                            );
                            data.push(json!({"name":i.name,"stats":stats}));
                        }
                    }
                    if data.is_empty() {
                        ui.message("No running applications");
                    }
                    ok(data)
                }
                _ => {
                    ui.table(&list);
                    ok(list)
                }
            }
        }
        Cmd::Services { instance } => automation::list(ui, instance).await,
        Cmd::Service { action } => {
            pipe.current = "Manage services";
            Box::pin(automation::service(ui, action, cli.offline)).await
        }
        Cmd::Migrate { instance, name } => {
            pipe.current = "Database migrations";
            automation::migrate(ui, instance, name).await
        }
        Cmd::Cache { action } => {
            pipe.current = "Repository cache";
            let clean = matches!(action, Some(args::Cache::Clean));
            let prune = matches!(action, Some(args::Cache::Prune));
            let c = capsule_core::cache::catalog(clean, prune)?;
            if !matches!(action, Some(args::Cache::Size)) {
                for e in &c.entries {
                    ui.field(&e.branch, &format!("{}  {}", e.repository, &e.commit[..7]));
                }
                ui.field("Analyses", &c.analyses.to_string());
                ui.field("Removed", &c.removed.to_string());
                ui.field("Damaged", &c.corrupt.to_string());
            }
            ui.field("Bytes", &c.bytes.to_string());
            ok(c)
        }
        Cmd::Completions { shell } => {
            use clap::CommandFactory;
            let name = if std::env::args_os().next().as_ref().is_some_and(|s| {
                std::path::Path::new(s)
                    .file_stem()
                    .is_some_and(|s| s == "cap")
            }) {
                "cap"
            } else {
                "capsule"
            };
            // Build Clap's recursive command tree away from the Windows main stack.
            let text = tokio::task::spawn_blocking(move || {
                let mut out = vec![];
                clap_complete::generate(shell, &mut Cli::command(), name, &mut out);
                String::from_utf8(out)
            })
            .await??;
            if !ui.json {
                print!("{text}");
            }
            ok(text)
        }
        Cmd::Explain { code } => automation::explain(ui, &code),
        Cmd::Env { action } => {
            pipe.current = "Manage environment";
            Box::pin(environment(ui, action)).await
        }
        Cmd::Logs(t) if ai.ai => {
            Box::pin(intelligence::instance(
                ui,
                pipe,
                &ai,
                Cmd::Logs(t),
                cli.offline,
            ))
            .await
        }
        Cmd::Logs(ref t) | Cmd::Shell(ref t) => {
            pipe.current = "Access instance";
            let i = Store::open()?.get(&t.name)?;
            let engine = Engine::connect().await?;
            if matches!(command, Cmd::Shell(_)) {
                ensure!(
                    ui.interactive,
                    "Shell requires an interactive terminal without --json"
                );
                engine.shell(&i.deployment).await?;
                ok(())
            } else {
                let text = engine.logs(&i.deployment, &i.keys).await?;
                if !ui.json {
                    println!("{text}");
                }
                ok(json!({"logs":text}))
            }
        }
        Cmd::Start(_) | Cmd::Stop(_) | Cmd::Restart(_) | Cmd::Remove { .. } => {
            pipe.current = "Manage instance";
            let (target, mut action) = match command {
                Cmd::Start(t) => (t, Action::Start),
                Cmd::Stop(t) => (t, Action::Stop),
                Cmd::Restart(t) => (t, Action::Restart),
                Cmd::Remove { target, purge_data } => (
                    target,
                    if purge_data {
                        Action::Purge(vec![])
                    } else {
                        Action::Remove
                    },
                ),
                _ => bail!("Unsupported lifecycle action"),
            };
            let store = Store::open()?;
            let current = store.get(&target.name)?;
            let purge = matches!(action, Action::Purge(_));
            let volumes: Vec<_> = current
                .deployment
                .services
                .iter()
                .filter_map(|s| s.volume.as_deref())
                .collect();
            if purge {
                ensure!(
                    ui.interactive
                        && ui.confirm(&format!(
                            "Permanently delete {} and its data volumes [{}]?",
                            target.name,
                            volumes.join(", ")
                        ))?,
                    "Data purge requires separate interactive confirmation"
                );
                action = Action::Purge(volumes.iter().map(|s| s.to_string()).collect());
            }
            let i = management::change_owned(
                &store,
                &Engine::connect().await?,
                &target.name,
                action,
                Some(&current.deployment.id),
            )
            .await?;
            if i.status == Status::Removing {
                ui.field("Removed", &i.name);
                if !purge && !volumes.is_empty() {
                    ui.field("Retained", &volumes.join(", "));
                }
                ok(json!({"removed":i.name,"purged":purge,"volumes":volumes}))
            } else {
                ui.instance(&i);
                ok(i)
            }
        }
    }
}

async fn analyze(pipe: &mut Pipeline<'_>, req: &Request) -> Result<capsule_core::Prepared> {
    tokio::select! {
        result=Box::pin(pipe.analyze(req))=>result,
        signal=tokio::signal::ctrl_c()=>{signal?;bail!("Interrupted by Ctrl+C")},
    }
}

async fn monitor(ui: &Ui, i: &Instance, ephemeral: bool) -> Result<()> {
    let engine = Engine::connect().await?;
    let mut keys = ui.keys();
    if keys.is_some() {
        ui.message("[L] Logs    [R] Restart    [S] Stats    [Q] Stop")
    } else {
        ui.message("Press Ctrl+C to stop.");
    }
    let store = Store::open()?;
    let interrupted = loop {
        tokio::select! {
                   signal = tokio::signal::ctrl_c() => { signal?; break true; },
        key=async{match &mut keys{Some(rx)=>rx.recv().await,None=>std::future::pending().await}}=>{
        let Some(key)=key else{keys=None;ui.message("Press Ctrl+C to stop.");continue};
        let current=store.get(&i.name)?;
        if current.deployment.id!=i.deployment.id{return Ok(())}
        match key{
        'q'=>break true,
        'r'=>{management::change_owned(&store,&engine,&i.name,Action::Restart,Some(&i.deployment.id)).await?;ui.message("Restarted");},
        's'=>{let stats=engine.stats(&current.deployment).await?;ui.field("CPU",stats["CPUPerc"].as_str().unwrap_or("?"));ui.field("Memory",stats["MemUsage"].as_str().unwrap_or("?"));},
        'l'=>ui.message(&engine.logs(&current.deployment,&current.keys).await?),
        _=>()
        }
        },
                   _ = tokio::time::sleep(Duration::from_secs(2)) => {
                       // A restart or environment edit can briefly stop both containers.
                       let Ok(_lock)=store.lock(&i.name) else {continue};
                       let Some(current)=store.lookup(&i.name)? else {return Ok(());};
                       if current.deployment.id!=i.deployment.id {return Ok(());}
                       if current.status==Status::Stopped {break true;}
                       if !engine.running(&current.deployment).await? {break false;}
                   }
               }
    };
    let action = if ephemeral {
        Action::Remove
    } else {
        Action::Stop
    };
    management::change_owned(&store, &engine, &i.name, action, Some(&i.deployment.id)).await?;
    ensure!(
        interrupted,
        "Application exited unexpectedly. Check the start command and application logs"
    );
    Ok(())
}

async fn environment(ui: &Ui, action: Env) -> Result<(Value, bool)> {
    let name = match &action {
        Env::Generate { name, .. } | Env::Add { name, .. } | Env::Remove { name, .. } => name,
        Env::Sources(t) | Env::List(t) | Env::Check(t) | Env::Edit(t) => &t.name,
    };
    let store = Store::open()?;
    let current = store.get(name)?;
    let mut vars = current.environment.clone();
    for (k, v) in &mut vars {
        v.classify(k);
        if v.state == "Missing" && current.keys.contains(k) {
            v.state = "Provided".into();
        }
    }
    if matches!(action, Env::Sources(_)) {
        for (k, v) in &vars {
            ui.field(k, &v.sources.iter().cloned().collect::<Vec<_>>().join(", "));
        }
        return ok(&vars);
    }
    if matches!(action, Env::List(_)) {
        ui.variables(&vars, &current.keys);
        return ok(json!({"variables":vars,"provided":current.keys,"persisted":current.persisted}));
    }
    let engine = Engine::connect().await?;
    let mut values = store::load_values(&current, &engine).await?;
    match action {
        Env::Generate { key, hex_bytes, .. } => {
            ensure!(
                !vars.get(&key).is_some_and(|v| v.state == "Managed"),
                "Cannot rotate a managed binding"
            );
            ensure!(
                policy::can_generate(&key)
                    || (key == "ENCRYPTION_KEY" && matches!(hex_bytes, Some(16 | 24 | 32))),
                "Only known local secrets are supported. For ENCRYPTION_KEY specify --hex-bytes 16, 24 or 32"
            );
            ensure!(
                key == "ENCRYPTION_KEY" || hex_bytes.is_none(),
                "--hex-bytes applies to ENCRYPTION_KEY"
            );
            if values.contains_key(&key) {
                ensure!(ui.interactive&&ui.confirm("Replace the existing secret? Sessions or encrypted data may become inaccessible.")?,"Existing secret preserved");
            }
            let v = vars.entry(key.clone()).or_default();
            v.secret = true;
            v.state = "Generated".into();
            v.sources.insert("user".into());
            values.insert(
                key,
                store::generate()[..usize::from(hex_bytes.unwrap_or(32)) * 2].to_owned(),
            );
        }
        Env::Add { key, .. } => {
            ensure!(
                !values.contains_key(&key),
                "Variable exists. Use capsule env edit"
            );
            let v = vars.entry(key.clone()).or_default();
            v.sources.insert("user".into());
            v.classify(&key);
            values.insert(key.clone(), ui.input(&key, true)?);
        }
        Env::Edit(_) => ui.configure(&mut vars, &mut values)?,
        Env::Remove { key, .. } => {
            ensure!(values.remove(&key).is_some(), "Variable is not set");
            if vars
                .get(&key)
                .is_some_and(|v| v.sources.iter().all(|s| s == "user" || s == "--env-file"))
            {
                vars.remove(&key);
            }
        }
        Env::Check(_) => {
            let actual = engine.values(&current.deployment, &current.keys).await?;
            let missing = capsule_detect::env::missing(&vars, &actual);
            let valid = missing.is_empty() && actual == values;
            if valid {
                ui.message("All required variables are present and match.");
            } else {
                ui.warning("Missing or inconsistent environment values");
            }
            return Ok((json!({"missing":missing,"in_sync":actual==values}), valid));
        }
        Env::Sources(_) | Env::List(_) => return ok(&vars),
    }
    capsule_core::services::update_states(&mut vars, &values);
    ui.warning("The container will be replaced. The application can read all provided variables.");
    let mut temporary =
        current.deployment.temporary_env || !current.persisted && !current.keys.is_empty();
    if !temporary && !values.is_empty() && store::probe().is_err() {
        ensure!(
            ui.temporary()?,
            "Unlock the credential store to save values"
        );
        temporary = true;
    }
    let i = management::replace_environment(&store, &engine, &current, vars, &values, temporary)
        .await?;
    ui.variables(&i.environment, &i.keys);
    ok(json!({"name":i.name,"variables":i.environment,"provided":i.keys}))
}
