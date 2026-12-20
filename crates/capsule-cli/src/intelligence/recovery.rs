use super::*;
use crate::project_tests;
use capsule_ai::diagnosis::identify;
use capsule_core::project_tests as suite;
use std::collections::BTreeSet;
use std::time::Instant;

#[derive(Default)]
struct Progress {
    errors: BTreeSet<String>,
    changes: BTreeSet<String>,
    applied: Vec<String>,
}
impl Progress {
    fn observe(&mut self, stage: &str, reason: &str) -> Result<()> {
        ensure!(
            self.errors.insert(format!("{stage} {reason}")),
            "Same failure repeated. Automatic recovery stopped"
        );
        Ok(())
    }
    fn change(&mut self, diff: &str) -> Result<()> {
        ensure!(
            self.changes.insert(diff.to_string()),
            "Repeated patch. No further changes were applied"
        );
        Ok(())
    }
}
fn report_dir() -> Result<PathBuf> {
    let dir = home()?.join("failures");
    fs::create_dir_all(&dir)?;
    ensure!(
        !policy::is_link(&fs::symlink_metadata(&dir)?),
        "Unsafe diagnostic directory"
    );
    Ok(dir)
}
pub(super) fn latest_failure(name: &str) -> Result<Value> {
    let mut latest = Value::Null;
    for entry in fs::read_dir(report_dir()?)? {
        let f = entry?;
        if !f.file_type()?.is_file()
            || f.metadata()?.len() > 2 << 20
            || f.path().extension().is_none_or(|e| e != "json")
        {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&fs::read(f.path())?) else {
            continue;
        };
        if value["diagnostics"]["name"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
            && value["timestamp"].as_u64() >= latest["timestamp"].as_u64()
        {
            latest = value;
        }
    }
    ensure!(
        !latest.is_null(),
        "Instance or failure report not found. Run cap ls"
    );
    Ok(latest["diagnostics"].take())
}
pub(super) fn failed_origin(id: &str) -> Result<Origin> {
    let id = uuid::Uuid::parse_str(id)?;
    let value: Value = serde_json::from_slice(
        &fs::read(report_dir()?.join(format!("{id}.json")))
            .context("Failed operation record unavailable")?,
    )?;
    Ok(serde_json::from_value(value["origin"].clone())?)
}

fn save_failure(id: &str, origin: &Origin, record: &Value) -> Result<()> {
    let dir = report_dir()?;
    let f = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer_pretty(
        &f,
        &json!({"origin":origin,"diagnostics":record,"timestamp":store::now()}),
    )?;
    f.persist(dir.join(format!("{id}.json")))?;
    Ok(())
}
struct Attempt {
    snapshot: Snapshot,
    name: String,
    redactor: Redactor,
    facts: Value,
}
impl Attempt {
    fn from_prepared(prepared: &Prepared) -> Result<Self> {
        let input = project::evidence(prepared);
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("evidence");
        capsule_core::source::copy_tree(input.root, &root, None, false)?;
        let snapshot = Snapshot {
            temp,
            root,
            origin: prepared.report.origin.clone(),
            fallback: input.name.into(),
        };
        Ok(Self {
            snapshot,
            name: input.name.into(),
            redactor: input.redactor,
            facts: input.facts,
        })
    }
    fn data(&self) -> InputData<'_> {
        InputData {
            name: &self.name,
            root: &self.snapshot.root,
            facts: self.facts.clone(),
            logs: String::new(),
            redactor: Redactor::new(&[]),
        }
    }
}

fn retry_copy(req: &mut Request, root: &Path, name: &str) -> Result<tempfile::TempDir> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join(name);
    capsule_core::source::copy_tree(root, &source, None, false)?;
    req.source = source.display().to_string();
    req.path = Some(".".into());
    req.branch = None;
    req.commit = None;
    req.fresh = false;
    req.tuning.fingerprint = None;
    req.overrides.name = Some(name.into());
    req.services.migrate = false;
    req.services.no_migrations = true;
    Ok(temp)
}
pub(crate) async fn launch(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    ai: &Intelligence,
    req: &mut Request,
    open: bool,
    detach: bool,
    ephemeral: bool,
) -> Result<Output> {
    pipe.current = "Intelligence";
    ensure!(
        !req.all,
        "Select one project with --path for assisted launch"
    );
    let mut client = Client::new(ui, ai)?;
    let started = Instant::now();
    let limit = ai.max_attempts.unwrap_or(3);
    let mut progress = Progress::default();
    let mut attempt = 0u32;
    let mut origin = None;
    let mut staging = None;
    let mut patch_db: Option<Patches> = None;
    let id = uuid::Uuid::new_v4().to_string();
    let mut last_report = Value::Null;
    let mut original_name = None;
    if ai.auto_fix {
        req.services.no_migrations = true;
    }
    pipe.capture_failure = true;
    let outcome = async {
        loop {
            ensure!(
                started.elapsed() < Duration::from_secs(1800),
                "Recovery time limit reached"
            );
            attempt += 1;
            pipe.failure_logs.clear();
            pipe.failure_state = None;
            if attempt > 1 {
                ui.message("Rebuilding the private copy and verifying readiness");
            }
            // Run static validation before connecting to Docker, even for broken manifests.
            let launch_mode = matches!(req.mode, Mode::Launch);
            req.mode = Mode::DryRun;
            let configure = req.add_env;
            if launch_mode {
                req.add_env = false;
            }
            let inspected = analyze(pipe, req).await;
            req.add_env = configure;
            if launch_mode {
                req.mode = Mode::Launch;
            }
            let (mut state, error) = match inspected {
                Ok(p) => {
                    ensure!(p.more.is_empty(), "Choose one application with --path");
                    if !launch_mode {
                        ui.plan(&p.report);
                        let input = project::evidence(&p);
                        let review =
                            "Review this dry-run plan for compatibility and missing dependencies.";
                        let a = client.ask(&input, review, false).await?;
                        return Ok((json!({"plan":p.report,"ai":a}), true));
                    }
                    let mut state = Attempt::from_prepared(&p)?;
                    origin.get_or_insert_with(|| p.report.origin.clone());
                    // Deploy an exact copy of the inspected tree. Never perform a second remote fetch.
                    let prior_source =
                        std::mem::replace(&mut req.source, state.snapshot.root.display().to_string());
                    let prior_path = req.path.replace(".".into());
                    let prior_branch = req.branch.take();
                    let prior_commit = req.commit.take();
                    let prior_name = req.overrides.name.replace(state.name.clone());
                    let ready = analyze(pipe, req).await;
                    req.source = prior_source;
                    req.path = prior_path;
                    req.branch = prior_branch;
                    req.commit = prior_commit;
                    req.overrides.name = prior_name;
                    let failed = match ready {
                        Ok(mut prepared) => {
                            prepared.report.origin =
                                origin.clone().context("Missing source metadata")?;
                            state.redactor = project::redact_variables(
                                &prepared.values,
                                &prepared.report.project.environment,
                            );
                            let mut tests=prepared.report.project.clone();
                            tests.configured=tests.managed.clone();
                            for spec in &mut tests.configured{spec.persistent=false;}
                            let mut approved=vec![];
                            if !progress.applied.is_empty(){
                                approved=suite::commands(&state.snapshot.root,&tests,"")?;
                                project_tests::approve(ui,&approved)?;
                            }
                            match pipe.launch(prepared, req).await {
                                Ok(i) => {
                                    let mut record = json!(i);
                                    record["name"]=json!(i.name);
                                    if let (Some(db),Some(last))=(&patch_db,progress.applied.last()){
                                        pipe.current="Verify recovery tests";
                                        let outcome=async {
                                            let mut results=vec![];
                                            if !approved.is_empty(){
                                                let image=&i.deployment.image_id;
                                                let engine=Engine::connect().await?.offline(req.offline);
                                                for job in &mut approved{job.fingerprint.push_str(image);}
                                                results=suite::run_suite(&state.snapshot.root,&tests,image,&approved,&engine).await?;
                                                project_tests::display(ui,&results);
                                            }
                                            Ok::<_,anyhow::Error>(results)
                                        }.await;
                                        let passed=outcome.as_ref().is_ok_and(|results|results.iter().all(|r|r.passed));
                                        let checks=db.record_checks(last,Some(true),Some(true),(!approved.is_empty()).then_some(passed),outcome.as_deref().unwrap_or_default());
                                        if !passed||checks.is_err(){
                                            management::change_owned(&Store::open()?,&Engine::connect().await?,&i.name,Action::Remove,Some(&i.deployment.id)).await?;
                                            checks?;
                                            outcome?;
                                            bail!("Project tests failed. Removed the new application and preserved persistent data")
                                        }
                                        record["tests"]=if approved.is_empty(){json!("No tests detected")}else{json!(outcome?)};
                                    }
                                    if let Some(db) = patch_db.take() {
                                        for (index, patch) in progress.applied.iter().enumerate() {
                                            Patches::deployed(
                                                &db,
                                                patch,
                                                &id,
                                                &i.deployment.id,
                                                index + 1 == progress.applied.len(),
                                            )?;
                                        }
                                    }
                                    record["recovery"] = json!({"attempts":attempt,"limit":limit,"patches":progress.applied,"build":"passed","readiness":"passed","source_changed":false});
                                    if !progress.applied.is_empty() {
                                        ui.field("Recovery",&format!("{attempt} / {limit} attempts, {} patches, build and readiness passed",progress.applied.len()));
                                        ui.message("Original repository unchanged.");
                                    }
                                    if attempt>1 {
                                        let file=report_dir()?.join(format!("{id}.json"));
                                        if file.is_file(){fs::remove_file(file)?;}
                                    }
                                    ui.instance(&i);
                                    if ui.quiet && !ui.json {
                                        println!("{}", i.url)
                                    }
                                    if open && open::that_detached(&i.url).is_err() {
                                        ui.warning("Open the URL manually");
                                    }
                                    if !detach {
                                        pipe.current = "Monitor application";
                                        monitor(ui, &i, ephemeral).await?;
                                    }
                                    return Ok((record, true));
                                }
                                Err(e) => {
                                    if let (Some(db),Some(last))=(&patch_db,progress.applied.last()){
                                        let (build,http)=match pipe.current{
                                            "Build Docker image"=>(Some(false),None),
                                            "Check HTTP readiness"=>(Some(true),Some(false)),
                                            "Start application"|"Create container"=>(Some(true),None),
                                            _=>(None,None)
                                        };
                                        db.record_checks(last,build,http,None,&[])?;
                                    }
                                    e
                                },
                            }
                        }
                        Err(e) => e,
                    };
                    (state, failed)
                }
                Err(e)
                    if matches!(
                        pipe.current,
                        "Detect technology"
                            | "Analyze environment"
                            | "Generate execution plan"
                            | "Validate security policy"
                    ) && !e.is::<policy::Policy>() =>
                {
                    let snapshot = project::snapshot(req).await?;
                    let name = req
                        .overrides
                        .name
                        .clone()
                        .unwrap_or_else(|| snapshot.fallback.to_ascii_lowercase());
                    let name = policy::name(&name).unwrap_or_else(|_| format!("project-{}", &id[..8]));
                    (
                        Attempt {
                            snapshot,
                            name,
                            redactor: Redactor::new(&[]),
                            facts: json!({}),
                        },
                        e,
                    )
                }
                Err(e) => return Err(e),
            };
            if error.is::<policy::Policy>()
                || error.to_string().contains("cancelled")
                || error.to_string().contains("Ctrl+C")
            {
                return Err(error);
            }
            let stage = pipe.current;
            let original = origin.get_or_insert_with(|| state.snapshot.origin.clone());
            let name = original_name.get_or_insert_with(|| state.name.clone());
            let message = state.redactor.clean(&error.to_string());
            let build = error.downcast_ref::<capsule_runtime::BuildFailure>();
            let tail = build.map_or(pipe.failure_logs.as_str(), |b| b.tail.as_str());
            let logs = state.redactor.clean(tail);
            let status = build.and_then(|b| b.exit_code.map(i64::from)).or_else(|| {
                pipe.failure_state
                    .as_ref()
                    .and_then(|v| v["exit_code"].as_i64())
            });
            let local = identify(stage, &format!("{logs}\n{message}"));
            last_report = json!({"name":name,"operation":id,"stage":stage,"attempt":attempt,"exit_code":status,"error":message,"local":local,"state":pipe.failure_state,"applied":progress.applied});
            save_failure(&id, original, &last_report)?;
            ui.field("Stage", stage);
            ui.warning(&message);
            if let Some(s) = status {
                ui.field("Exit code", &s.to_string())
            }
            if let Some(m) = &local {
                ui.field("Local evidence", &policy::clean(&m.evidence));
                ui.field("Check", m.suggestion);
            }
            if matches!(
                stage,
                "Check requirements" | "Database migrations" | "Prepare isolation"
            ) || message.contains("Cleanup incomplete")
                || message.contains("already exists")
            {
                return Err(error);
            }
            pipe.current = "Intelligence";
            progress.observe(stage, local.as_ref().map_or(&message, |f| &f.evidence))?;
            if attempt >= limit && attempt > 1 {
                bail!("Automatic repair limit reached")
            }
            let redactor = std::mem::replace(&mut state.redactor, Redactor::new(&[]));
            let mut input = state.data();
            input.redactor = redactor;
            input.logs = logs;
            input.facts["failure"] = last_report.clone();
            let task = match local.as_ref().map(|f| f.category) {
                Some("runtime_mismatch")=>"Compare runtime constraints in the excerpts with the local failure. For a compatible runtime repair use type update_runtime, target node or python, numeric version string in value, original empty. Set requires_confirmation to true.",
                _=>"Diagnose this failure from evidence only. Propose a minimal reversible repair when justified. Use an empty changes array if a manual decision is needed."
            };
            let answer = client.ask(&input, task, true).await?;
            last_report["ai"] = json!(answer.proposal);
            if answer.proposal.changes.is_empty() {
                bail!("Manual intervention required. No verifiable repair proposed")
            }
            pipe.current = "Patch review";
            ui.message("Validating");
            let engine = Patches::new(&home()?, name)?;
            let patch = engine.propose(input.root, &id, &answer.proposal, &input.redactor)?;
            progress.change(&patch.diff)?;
            last_report["patch"] = json!(patch.id);
            ui.field("Patch", &patch.id);
            ui.message(&patch.diff);
            if ai.patch_only || attempt >= limit {
                bail!(
                    "Review the proposal with cap patch show {name} {}",
                    patch.id
                )
            }
            if !(ai.auto_fix && patch.automatic) {
                ensure!(
                    ui.interactive
                        && !ui.quiet
                        && ui.confirm("Apply this change in isolation and rebuild?")?,
                    "Manual approval required. Use cap patch show {name} {}",
                    patch.id
                );
            }
            ensure!(
                started.elapsed() < Duration::from_secs(1800),
                "Recovery time limit reached"
            );
            ui.message("Applying in isolation");
            let private = engine.apply(&patch.id, input.root)?;
            patch_db = Some(engine);
            progress.applied.push(patch.id);
            staging = Some(retry_copy(req, &private, name)?);
        }
    }.await;
    drop(staging);
    if let Err(e) = &outcome {
        if let Some(db) = &patch_db {
            ui.message("Rolling back isolated changes");
            for patch in progress.applied.iter().rev() {
                db.verify(patch, false)?;
                db.revert(patch)?;
            }
        }
        if let Some(original) = &origin
            && last_report.is_object()
        {
            let (code, exit, hint) = error_info(e, pipe.current);
            last_report["code"] = json!(code);
            last_report["exit_status"] = json!(exit);
            last_report["hint"] = json!(hint);
            last_report["stopped"] = json!(Redactor::new(&[]).clean(&e.to_string()));
            save_failure(&id, original, &last_report)?;
            ui.field(
                "Report",
                &report_dir()?
                    .join(format!("{id}.json"))
                    .display()
                    .to_string(),
            );
            if ui.json {
                return Ok((
                    json!({"failure":last_report,"rolled_back":progress.applied}),
                    false,
                ));
            }
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_failures_and_diffs_stop() -> Result<()> {
        let mut p = Progress::default();
        p.observe("build", "version mismatch")?;
        p.change("version = 22")?;
        assert!(p.observe("build", "version mismatch").is_err());
        assert!(p.change("version = 22").is_err());
        Ok(())
    }
}
