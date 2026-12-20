use super::*;
use capsule_ai::diagnosis::identify;

pub(crate) async fn doctor(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    ai: &Intelligence,
    checks: Value,
    healthy: bool,
) -> Result<Output> {
    pipe.current = "Intelligence";
    let dir = tempfile::tempdir()?;
    let facts = checks
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| json!({"check":c["check"],"ok":c["ok"],"required":c["required"]}))
        .collect::<Vec<_>>();
    let input = InputData::empty("doctor", dir.path(), json!({"checks":facts}));
    let a=Client::new(ui,ai)?.ask(&input,"Explain failed system checks and safe next steps. Do not assume unavailable checks are failures.",false).await?;
    Ok((json!({"checks":checks,"ai":a}), healthy))
}

async fn inspect<'a>(i: &'a Instance, root: &'a Path) -> Result<InputData<'a>> {
    let d = &i.deployment;
    let topology=d.services.iter().map(|s|json!({"service":s.spec.kind,"version":s.spec.version,"internal_port":s.spec.kind.provider().port})).collect::<Vec<_>>();
    let missing = i
        .environment
        .iter()
        .filter(|(k, v)| v.required && !i.keys.contains(k))
        .map(|(k, _)| k.clone())
        .collect::<Vec<_>>();
    let mut input = InputData::empty(
        &i.name,
        root,
        json!({"name":i.name,"runtime":i.runtime,"framework":i.framework,"last_status":i.status,"services":topology,"missing":missing,"environment":i.environment.keys().collect::<Vec<_>>(),"migration_status":d.migration_status,"limits":d.limits,"docker":"Unavailable"}),
    );
    let mut have_values = false;
    if let Ok(engine) = Engine::connect().await {
        if let Ok(values) = engine.values(d, &i.keys).await {
            have_values = true;
            input.redactor = project::redact_variables(&values, &i.environment);
            let mut hints = vec![];
            for (k, v) in &values {
                let lower = v.to_lowercase();
                let host = lower.split_once("://").map_or(lower.as_str(), |(_, url)| {
                    url.split('/')
                        .next()
                        .unwrap_or_default()
                        .rsplit('@')
                        .next()
                        .unwrap_or_default()
                });
                if ["localhost", "127.0.0.1", "[::1]"]
                    .iter()
                    .any(|h| host == *h || host.starts_with(&format!("{h}:")))
                {
                    for s in &d.services {
                        let p = s.spec.kind.provider();
                        if s.spec.bindings().contains_key(k)
                            || k == "DB_HOST" && !s.spec.kind.cache()
                        {
                            hints.push(format!("{k} uses loopback. Managed {} is reachable at {}:{} inside the app network.",p.title,p.name,p.port))
                        }
                    }
                }
            }
            input.facts["hints"] = json!(hints);
            input.logs = engine.logs(d, &i.keys).await.unwrap_or_default();
        }
        input.facts["docker"] = engine
            .diagnostics(d)
            .await
            .unwrap_or_else(|_| json!("Container missing or ownership not verified"));
        if input.facts["docker"]["running"] == true
            && let Ok(stats) = engine.stats(d).await
        {
            input.facts["resources"] =
                json!({"cpu":stats["CPUPerc"],"memory":stats["MemUsage"],"pids":stats["PIDs"]});
        }
    }
    if !have_values
        && i.persisted
        && let Ok(values) = store::saved_values(i)
    {
        input.redactor = project::redact_variables(&values, &i.environment);
        have_values = true;
    }
    input.facts["runtime_redaction_available"] = json!(have_values || i.keys.is_empty());
    input.logs = input.redactor.clean(&input.logs);
    input.logs = input.logs[input
        .logs
        .ceil_char_boundary(input.logs.len().saturating_sub(32768))..]
        .to_string();
    input.facts["signature"] = json!(identify("", &input.logs));
    input.facts = project::safe_json(&input.facts, &input.redactor);
    Ok(input)
}
pub(crate) async fn instance(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    ai: &Intelligence,
    cmd: Cmd,
    offline: bool,
) -> Result<Output> {
    let name = match &cmd {
        Cmd::Ask { instance, .. } => instance,
        Cmd::Fix(t) | Cmd::Diagnose(t) | Cmd::Chat(t) | Cmd::Logs(t) => &t.name,
        _ => bail!("Expected an instance"),
    };
    pipe.current = "Diagnose instance";
    let store = Store::open()?;
    let Some(i) = store.lookup(name)? else {
        return after_failure(ui, pipe, ai, &cmd, name, offline).await;
    };
    let local = matches!(cmd, Cmd::Diagnose(_)) && !ai.ai && ai.provider.is_none();
    let empty = tempfile::tempdir()?;
    let source = if local || matches!(cmd, Cmd::Logs(_)) {
        None
    } else {
        let result = project::instance_snapshot(&i, offline).await;
        if let Err(e) = &result {
            if matches!(cmd, Cmd::Fix(_)) || e.to_string().contains("Ctrl+C") {
                bail!("{e}")
            }
            ui.warning("Source unavailable. Using instance metadata and logs only.");
        }
        result.ok()
    };
    let input = inspect(
        &i,
        source.as_ref().map_or_else(|| empty.path(), |s| &s.root),
    )
    .await?;
    let mut data = input.facts.clone();
    data["recent_logs"] = json!(input.logs);
    if matches!(cmd, Cmd::Diagnose(_)) {
        ui.field("Instance", name);
        ui.field(
            "Container",
            data["docker"]["state"].as_str().unwrap_or("Unavailable"),
        );
        for (field, key) in [
            ("Exit code", "exit_code"),
            ("Health", "health"),
            ("Restarts", "restart_count"),
            ("App network", "attached_to_instance_network"),
        ] {
            if !data["docker"][key].is_null() {
                ui.field(field, &data["docker"][key].to_string())
            }
        }
        for s in data["docker"]["services"].as_array().into_iter().flatten() {
            ui.field(
                s["provider"].as_str().unwrap_or("Service"),
                &format!("running {}, health {}", s["running"], s["health"]),
            )
        }
        if !data["resources"].is_null() {
            ui.field("Resources", &data["resources"].to_string())
        }
        ui.field("Missing", &data["missing"].to_string());
        for h in data["hints"].as_array().into_iter().flatten() {
            ui.warning(h.as_str().unwrap_or_default())
        }
        if let Some(h) = data["signature"]["suggestion"].as_str() {
            ui.field("Local lead", h)
        }
    }
    if local {
        return ok(data);
    }
    pipe.current = "Intelligence";
    ensure!(
        input.facts["runtime_redaction_available"] == true,
        "Cannot verify runtime secret redaction. Unlock the OS credential store or reconnect Docker before AI analysis"
    );
    let mut client = Client::new(ui, ai)?;
    let edit = matches!(cmd, Cmd::Fix(_));
    let question = match &cmd {
        Cmd::Ask { question, .. } => question.as_str(),
        Cmd::Chat(_) => return chat(&mut client, &input).await,
        Cmd::Logs(_) => {
            ui.message(&input.logs);
            "Explain recent log errors. Separate observations from possible causes."
        }
        Cmd::Fix(_) => {
            "Propose the smallest reversible repair based on the observed problem. Never change secrets."
        }
        _ => "Explain local diagnostic results and recommend safe checks.",
    };
    let answer = client.ask(&input, question, edit).await?;
    if edit && !answer.proposal.changes.is_empty() {
        pipe.current = "Patch review";
        let patches = Patches::new(&home()?, name)?;
        ui.message("Validating");
        let p = patches.propose(
            input.root,
            &i.deployment.id,
            &answer.proposal,
            &input.redactor,
        )?;
        ui.message(&p.diff);
        ui.field("Patch", &p.id);
        if !ai.patch_only
            && ui.interactive
            && ui.confirm("Apply in a private copy and verify with a separate test launch?")?
        {
            review::apply(ui, pipe, &patches, &p, input.root, &i, offline).await?;
        }
        data["patch"] = json!(patches.get(&p.id)?);
    }
    data["ai"] = json!(answer);
    ok(data)
}

async fn after_failure(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    ai: &Intelligence,
    cmd: &Cmd,
    name: &str,
    offline: bool,
) -> Result<Output> {
    let mut report = recovery::latest_failure(name)?;
    let id = report["operation"]
        .as_str()
        .context("Missing recovery operation")?
        .to_owned();
    ui.field("Failed launch", name);
    ui.field("Stage", report["stage"].as_str().unwrap_or_default());
    ui.warning(report["error"].as_str().unwrap_or_default());
    if let Some(hint) = report["local"]["suggestion"].as_str() {
        ui.field("Local lead", hint)
    }
    if matches!(cmd, Cmd::Diagnose(_)) && !ai.ai && ai.provider.is_none() {
        return ok(report);
    }
    ensure!(
        !matches!(cmd, Cmd::Logs(_)),
        "No live container. Use cap diagnose to review the failed launch"
    );
    pipe.current = "Intelligence";
    let origin = recovery::failed_origin(&id)?;
    let snapshot = project::snapshot(&project::original(&origin, offline)).await?;
    let input = InputData::empty(
        name,
        &snapshot.root,
        json!({"observed_stop":report["error"],"stage":report["stage"],"previous_failure":report}),
    );
    let mut client = Client::new(ui, ai)?;
    if matches!(cmd, Cmd::Chat(_)) {
        return chat(&mut client, &input).await;
    }
    let edit = matches!(cmd, Cmd::Fix(_));
    let question = match cmd {
        Cmd::Ask { question, .. } => question.as_str(),
        Cmd::Fix(_) => {
            "Review this failed launch. Propose only a minimal safe repair supported by evidence."
        }
        _ => "Explain the last recorded failure and safe manual checks.",
    };
    let answer = client.ask(&input, question, edit).await?;
    if edit && !answer.proposal.changes.is_empty() {
        pipe.current = "Patch review";
        let db = Patches::new(&home()?, name)?;
        let p = db.propose(input.root, &id, &answer.proposal, &input.redactor)?;
        ui.message(&p.diff);
        ui.field("Apply", &format!("cap patch apply {name} {}", p.id));
        report["patch"] = json!(p);
    }
    report["ai"] = json!(answer);
    ok(report)
}

async fn chat(client: &mut Client<'_>, input: &InputData<'_>) -> Result<Output> {
    let ui = client.ui;
    ensure!(
        ui.interactive && !ui.quiet,
        "Chat requires an interactive terminal. Use cap ask for JSON and CI"
    );
    ui.field("Project", input.name);
    ui.field("Provider", client.config.provider.title());
    ui.field(
        "Runtime",
        input.facts["runtime"].as_str().unwrap_or("Unknown"),
    );
    ui.message("Read-only chat. Use /help for commands and cap fix to review changes.");
    let mut question = "Summarize this project".to_string();
    loop {
        let line = dialoguer::Input::<String>::new()
            .with_prompt(">")
            .allow_empty(true)
            .interact_text()?;
        match line.trim() {
            "" => continue,
            "/help" => ui.message(
                "/clear /history /context /files /services /logs /model /provider /usage /exit",
            ),
            "/clear" => {
                client.turns.clear();
                if !client.ai.no_history {
                    client.ledger.clear(Some(input.name))?;
                }
                ui.message("Conversation cleared");
            }
            "/history" => {
                let turns = if client.ai.no_history {
                    client.turns.clone()
                } else {
                    client.ledger.history(Some(input.name))?
                };
                for row in turns {
                    ui.message(&row.to_string());
                }
            }
            "/context" => ui.message(&input.context(&question, client.config.context_limit)?.text),
            "/files" => ui.message(
                &input
                    .context(&question, client.config.context_limit)?
                    .files
                    .join("\n  "),
            ),
            "/services" => ui.message(&input.facts["services"].to_string()),
            "/logs" => ui.message(&input.logs),
            "/model" => ui.message(if client.config.model.is_empty() {
                "Provider default"
            } else {
                &client.config.model
            }),
            "/provider" => ui.message(client.config.provider.title()),
            "/usage" => {
                admin::usage(ui, &client.ledger)?;
            }
            "/exit" => break,
            q if q.starts_with('/') => ui.warning("Unknown command. Use /help"),
            q => {
                question = q.into();
                client.ask(input, q, false).await?;
            }
        }
    }
    ok(json!({"requests":client.session.requests}))
}
