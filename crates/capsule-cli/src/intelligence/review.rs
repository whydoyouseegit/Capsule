use super::*;
use crate::project_tests;
use args::PatchAction;
use capsule_patches::Patch;

pub(crate) fn patches(ui: &Ui, name: &str) -> Result<Output> {
    let list = Patches::new(&home()?, name)?.list()?;
    if list.is_empty() {
        ui.message("No patches recorded.")
    }
    for p in &list {
        ui.message(&format!(
            "{}  {}  {}  {}",
            p.id,
            p.stage,
            p.verification,
            policy::clean(&p.proposal.summary)
        ))
    }
    ok(list)
}
pub(crate) async fn patch(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    action: PatchAction,
    offline: bool,
) -> Result<Output> {
    pipe.current = "Patch review";
    let t = match &action {
        PatchAction::Show(v)
        | PatchAction::Revert(v)
        | PatchAction::Apply(v)
        | PatchAction::Reject(v)
        | PatchAction::Verify(v)
        | PatchAction::Export { patch: v, .. } => v,
    };
    let engine = Patches::new(&home()?, &t.instance)?;
    let p = engine.get(&t.id)?;
    match &action {
        PatchAction::Show(_) => {
            ui.field("Reason", &policy::clean(&p.proposal.summary));
            ui.field("Status", &p.stage);
            ui.field("Source", &p.source);
            ui.field("Files", &p.files.join(", "));
            for (name, result) in [("Build", p.build), ("Tests", p.tests), ("HTTP", p.http)] {
                ui.field(
                    name,
                    match result {
                        Some(true) => "Passed",
                        Some(false) => "Failed",
                        None => "N/A",
                    },
                );
            }
            project_tests::display(ui, &p.test_results);
            ui.field("Verification", &p.verification);
            ui.message(&p.diff);
        }
        PatchAction::Export {
            output_file,
            sequence,
            ..
        } => {
            let mut ids = vec![p.id.clone()];
            ids.extend(sequence.iter().cloned());
            let snapshot = engine.snapshot(&p.id, offline).await?;
            let diff = engine.export_sequence(&ids, &snapshot.root)?;
            let path = output_file
                .clone()
                .unwrap_or_else(|| PathBuf::from(format!("{}.patch", t.id)));
            ensure!(
                path.extension().is_some_and(|s| s == "patch"),
                "Choose an output path ending in .patch"
            );
            write_new(&path, &diff)?;
            ui.field("Exported", &path.display().to_string());
            return ok(json!({"path":path}));
        }
        PatchAction::Reject(_) => {
            engine.reject(&p.id)?;
            ui.message("Proposal rejected.");
        }
        PatchAction::Verify(_) => {
            ensure!(
                ui.yes
                    || ui.interactive
                        && !ui.quiet
                        && ui
                            .confirm("Rebuild this private workspace and check HTTP readiness?")?,
                "Verification cancelled"
            );
            check(ui, pipe, &engine, &p, offline).await?;
        }
        PatchAction::Revert(_) => {
            ui.message("Rolling back isolated workspace");
            engine.revert(&p.id)?;
            ui.message("Private workspace reverted. Running containers and original files were left intact.");
        }
        PatchAction::Apply(_) => {
            ui.message(&p.diff);
            ensure!(
                ui.interactive
                    && !ui.quiet
                    && ui.confirm(
                        "Apply this diff to a private copy and verify with a separate test launch?"
                    )?,
                "Patch cancelled. Interactive approval required"
            );
            let snapshot = engine.snapshot(&p.id, offline).await?;
            verify(ui, pipe, &engine, &p, &snapshot.root, offline).await?;
        }
    }
    ok(engine.get(&t.id)?)
}

pub(super) async fn apply(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    engine: &Patches,
    p: &Patch,
    root: &Path,
    i: &Instance,
    offline: bool,
) -> Result<()> {
    ensure!(
        i.deployment.id == p.instance_id,
        "Patch belongs to an older instance"
    );
    verify(ui, pipe, engine, p, root, offline).await
}

async fn check(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    engine: &Patches,
    p: &Patch,
    offline: bool,
) -> Result<()> {
    pipe.current = "Validate test plan";
    project_tests::approve(ui, &engine.verification_tests(&p.id)?)?;
    pipe.current = "Verify isolated patch";
    ui.message("Verifying with a clean build, detected tests and HTTP readiness probe");
    let verified = engine.verify_workspace(&p.id, offline).await;
    project_tests::display(ui, &engine.get(&p.id)?.test_results);
    verified?;
    ui.message("Verification passed. Export the diff to change your original project.");
    Ok(())
}

async fn verify(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    engine: &Patches,
    p: &Patch,
    root: &Path,
    offline: bool,
) -> Result<()> {
    ui.message("Applying in isolation");
    engine.apply(&p.id, root)?;
    if let Err(e) = check(ui, pipe, engine, p, offline).await {
        ui.warning("Verification incomplete or failed. Rolling back the isolated copy.");
        engine.revert(&p.id)?;
        return Err(e);
    }
    Ok(())
}

fn checked_write(path: &Path, previous: Option<&str>, next: &str) -> Result<()> {
    use std::io::Write;
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().context("Missing parent directory")?)?;
    tmp.write_all(next.as_bytes())?;
    tmp.as_file().sync_all()?;
    if let Some(before) = previous {
        ensure!(
            fs::symlink_metadata(path)?.is_file() && fs::read_to_string(path)? == before,
            "File changed during review"
        );
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)
            .context("Existing file preserved")?;
    }
    Ok(())
}
pub(crate) async fn init(
    ui: &Ui,
    pipe: &mut Pipeline<'_>,
    ai: &Intelligence,
    req: &Request,
) -> Result<Output> {
    let detected = analyze(pipe, req).await;
    let fallback;
    let (input, origin, initial) = match &detected {
        Ok(p) => (
            project::evidence(p),
            p.report.origin.clone(),
            Some(&p.report.project),
        ),
        Err(e)
            if matches!(pipe.current, "Detect technology" | "Analyze environment")
                && !e.is::<policy::Policy>() =>
        {
            fallback = project::snapshot(req).await?;
            let input = InputData::empty(
                &fallback.fallback,
                &fallback.root,
                json!({"detection_error":e.to_string()}),
            );
            (input, fallback.origin.clone(), None)
        }
        Err(e) => bail!("{e}"),
    };
    pipe.current = "Intelligence";
    let incomplete = initial.is_none_or(|p| !p.runnable);
    let task = if incomplete {
        "Recommend only missing or incorrect capsule.yaml settings. Prefer existing package scripts. No dependencies or source edits. Use [] if uncertain. Every change requires confirmation."
    } else {
        "Review the detected plan for configuration risks. Cite available evidence. Capsule will generate the supported files locally."
    };
    let answer = Client::new(ui, ai)?.ask(&input, task, incomplete).await?;
    ensure!(
        answer.proposal.changes.iter().all(|c| !matches!(
            c.kind.as_str(),
            "text_patch" | "add_dependency" | "update_dependency" | "update_generated_dockerfile"
        )),
        "Initialization accepts only configuration suggestions"
    );
    let dest = Path::new(&origin.source).join(&origin.path);
    let scratch = tempfile::tempdir()?;
    let workspace = scratch.path().join("source");
    capsule_core::source::copy_tree(input.root, &workspace, None, false)?;
    if !workspace.join("capsule.yaml").exists()
        && let Some(p) = initial
    {
        let mut cfg = p.template();
        cfg.version = 2;
        fs::write(
            workspace.join("capsule.yaml"),
            serde_yaml_ng::to_string(&cfg)?,
        )?;
    }
    pipe.current = "Patch review";
    let root = if answer.proposal.changes.is_empty() {
        workspace
    } else {
        let db = tempfile::tempdir()?;
        let engine = Patches::new(db.path(), "init")?;
        let p = engine.propose(&workspace, "init", &answer.proposal, &input.redactor)?;
        let updated = engine.apply(&p.id, &workspace)?;
        fs::write(
            workspace.join("capsule.yaml"),
            fs::read(updated.join("capsule.yaml"))?,
        )?;
        workspace
    };
    let yaml = fs::read_to_string(root.join("capsule.yaml"))
        .context("No valid project config could be generated")?;
    capsule_patches::validate_schema(&yaml)?;
    let files = capsule_detect::files(&root)?;
    let mut plan = capsule_detect::detect(&root, input.name, &files, &Default::default())?;
    capsule_detect::analyze_env(&mut plan, &root, &files)?;
    let mut yaml = yaml;
    let mut outputs = vec![];
    if ai.scaffold {
        if plan.language != "Docker" && plan.runnable {
            let mut cfg = capsule_detect::config::Config::parse(&yaml)?;
            cfg.build = Default::default();
            yaml = serde_yaml_ng::to_string(&cfg)?;
            capsule_patches::validate_schema(&yaml)?;
            outputs.push((
                "Dockerfile",
                capsule_detect::docker::generate(&plan, &root)?,
            ));
            outputs.push((".dockerignore", policy::IGNORE.into()));
        }
        if !plan.environment.is_empty() {
            outputs.push((
                ".env.example",
                plan.environment.keys().map(|k| format!("{k}=\n")).collect(),
            ));
        }
    }
    outputs.insert(0, ("capsule.yaml", yaml));
    for (name, content) in &outputs {
        fs::write(root.join(name), content)?;
    }
    let files = capsule_detect::files(&root)?;
    let mut final_plan = capsule_detect::detect(&root, input.name, &files, &Default::default())?;
    capsule_detect::analyze_env(&mut final_plan, &root, &files)?;
    let mut preview = Vec::new();
    let mut changes = vec![];
    for (name, next) in outputs {
        let path = dest.join(name);
        let old = if path.try_exists()? {
            ensure!(
                fs::symlink_metadata(&path)?.is_file() && fs::metadata(&path)?.len() < 2 << 20,
                "Unsafe existing output path"
            );
            Some(fs::read_to_string(&path)?)
        } else {
            None
        };
        if old.as_deref() == Some(&next) {
            continue;
        }
        let clean = input.redactor.clean(&next);
        ensure!(
            clean == next || name == ".env.example",
            "Sensitive data detected in generated file. Review configuration manually"
        );
        let mut diff = format!("--- a/{name}\n+++ b/{name}\n");
        if let Some(before) = &old {
            let previous = if name == ".env.example" {
                before
                    .lines()
                    .filter_map(|line| line.split_once('='))
                    .filter_map(|(k, _)| policy::key(k.trim()).ok())
                    .map(|key| format!("{key}=<redacted>"))
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                input.redactor.clean(before)
            };
            for line in previous.lines() {
                diff.push_str(&format!("-{line}\n"));
            }
        }
        for line in clean.lines() {
            diff.push_str(&format!("+{line}\n"));
        }
        ui.message(&diff);
        preview.push(diff);
        changes.push((path, old, next));
    }
    let mut saved = vec![];
    if ui.interactive
        && !ui.quiet
        && !changes.is_empty()
        && ui.confirm("Save these reviewed files to the original project?")?
    {
        for (p, old, new) in &changes {
            checked_write(p, old.as_deref(), new)?;
            ui.field(
                "Saved",
                p.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("project file"),
            );
            saved.push(p);
        }
    } else if !changes.is_empty() {
        ui.message("Preview only. Saving requires interactive approval.");
    }
    ok(json!({"diff":preview,"saved":saved,"ai":answer}))
}
