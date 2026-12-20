use super::*;
pub(super) use capsule_patches::advice::redact_variables;
pub(super) fn evidence(prepared: &Prepared) -> InputData<'_> {
    let p = &prepared.report.project;
    let required = p
        .environment
        .iter()
        .filter(|(_, v)| v.required)
        .map(|(k, _)| k)
        .collect::<Vec<_>>();
    let facts = json!({"name":p.name,"runtime":p.runtime(),"language":p.language,"framework":p.framework,"package_manager":p.manager,"build":p.build,"install":p.install,"entry_point":p.start,"port":p.internal_port,"services":p.infrastructure,"managed":p.managed,"environment":p.environment.keys().collect::<Vec<_>>(),"required":required,"missing":prepared.report.missing,"warnings":p.warnings,"runnable":p.runnable,"migration":p.migration,"revision":prepared.report.origin.commit});
    InputData {
        name: &p.name,
        root: &prepared.snapshot.root,
        facts,
        logs: String::new(),
        redactor: redact_variables(&prepared.values, &p.environment),
    }
}
pub(super) fn safe_json(v: &Value, r: &Redactor) -> Value {
    match v {
        Value::String(s) => json!(r.clean(s)),
        Value::Array(a) => Value::Array(a.iter().map(|x| safe_json(x, r)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| (r.clean(k), safe_json(v, r)))
                .collect(),
        ),
        x => x.clone(),
    }
}
pub(super) async fn snapshot(req: &Request) -> Result<Snapshot> {
    let src = capsule_core::source::parse(&req.source)?;
    if let Source::Local(ref root) = src
        && let Ok(storage) = store::root()?.canonicalize()
    {
        ensure!(
            !root.starts_with(&storage) && !storage.starts_with(root),
            "Select an application outside Capsule storage"
        );
    }
    let exclude = req
        .env_file
        .as_deref()
        .map(Path::canonicalize)
        .transpose()?;
    let mut s = tokio::select! {
    r=capsule_core::cache::snapshot(src,req,exclude.as_deref())=>r?.0,
    _=tokio::signal::ctrl_c()=>bail!("Interrupted by Ctrl+C")
    };
    if let Some(dir) = &req.path {
        s.select(dir)?
    }
    Ok(s)
}
pub(super) async fn instance_snapshot(i: &Instance, offline: bool) -> Result<Snapshot> {
    let db = Patches::new(&home()?, &i.name)?;
    if let Some(active) = db.list()?.into_iter().find(|p| {
        p.instance_id == i.deployment.id
            && p.status == "applied"
            && p.verification == "passed"
            && p.deployed
    }) {
        let root = db.workspace(&active.id)?;
        return Snapshot::make(Source::Local(root), None, None, None).await;
    }
    snapshot(&original(&i.origin, offline)).await
}

pub(super) fn original(origin: &Origin, offline: bool) -> Request {
    Request {
        source: origin
            .repository_url
            .clone()
            .unwrap_or_else(|| origin.source.clone()),
        commit: origin.repository_url.as_ref().and(origin.commit.clone()),
        path: Some(PathBuf::from(&origin.path)),
        offline,
        ..Default::default()
    }
}

pub(crate) async fn analyze_project(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    ai: &Intelligence,
    req: &Request,
    out: Option<PathBuf>,
) -> Result<Output> {
    let result = analyze(pipe, req).await;
    let ask = ai.ai
        || ai.provider.is_some()
        || (ai.local_only && !req.offline)
        || Config::read(&home()?)?.enabled;
    let fallback;
    let (mut input, template) = match &result {
        Ok(p) => {
            ui.plan(&p.report);
            let input = evidence(p);
            let template = input
                .redactor
                .clean(&serde_yaml_ng::to_string(&p.report.project.template())?);
            (input, Some(template))
        }
        Err(e)
            if matches!(
                pipe.current,
                "Detect technology" | "Analyze environment" | "Generate execution plan"
            ) && !e.is::<policy::Policy>() =>
        {
            fallback = snapshot(req).await?;
            let r = Redactor::new(&[]);
            let msg = r.clean(&e.to_string());
            ui.warning(&msg);
            (
                InputData::empty(
                    &fallback.fallback,
                    &fallback.root,
                    json!({"detection_error":msg}),
                ),
                None,
            )
        }
        Err(e) => return Err(anyhow::anyhow!("{}", e)),
    };
    pipe.current = "Intelligence";
    input.facts = safe_json(&input.facts, &input.redactor);
    let question = "Explain the purpose, architecture, languages, entry points, services, dependencies, required environment names, build, startup, compatibility risks and recommended Capsule settings. Cite files and lines. Label unknowns.";
    let mut v = json!({"facts":input.facts,"recommended_config":template,"ai":null});
    if ask {
        let mut client = Client::new(ui, ai)?;
        let a = client.ask(&input, question, false).await?;
        v["ai"] = json!(a);
    } else {
        ui.message("Local facts only. Use cap ai setup for model-assisted analysis.");
        if ai.show_context {
            let ctx = input.context(question, ai.context_limit.unwrap_or(6000))?;
            ui.message(&ctx.text);
            v["context"] = preview(&ctx, true);
        }
    }
    if let Some(path) = out {
        let mut report = format!(
            "# Capsule project analysis\n\n## Local findings\n\n```json\n{}\n```\n",
            serde_json::to_string_pretty(&v["facts"])?
        );
        if let Some(t) = template {
            report.push_str(&format!(
                "\n## Suggested configuration\n\n```yaml\n{t}\n```\n"
            ));
        }
        if let Some(summary) = v["ai"]["proposal"]["summary"].as_str() {
            report.push_str(&format!(
                "\n## AI interpretation\n\n    {}\n",
                summary.replace('\n', "\n    ")
            ));
            if let Some(evidence) = v["ai"]["proposal"]["evidence"].as_array() {
                for e in evidence {
                    report.push_str(&format!(
                        "\n    {}\n",
                        e.as_str().unwrap_or_default().replace('\n', "\n    ")
                    ));
                }
            }
        }
        write_new(&path, &report)?;
        ui.field("Saved", &path.display().to_string());
        v["output_file"] = json!(path);
    }
    ok(v)
}
