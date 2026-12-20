use anyhow::Result;
use capsule_context::Redactor;
use capsule_detect::{self as detect, Plan};
use capsule_patches::{Change, Engine, Proposal};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/ai")
        .join(name)
}

fn inspect(root: &Path) -> Result<Plan> {
    let files = detect::files(root)?;
    let mut p = detect::detect(root, "broken", &files, &Default::default())?;
    detect::analyze_env(&mut p, root, &files)?;
    Ok(p)
}

fn edit(kind: &str, target: &str, value: &str) -> Proposal {
    Proposal {
        category: "configuration_error".into(),
        summary: "Repair a synthetic configuration in isolation".into(),
        evidence: vec![],
        changes: vec![Change {
            kind: kind.into(),
            target: target.into(),
            value: value.into(),
            original: String::new(),
        }],
        requires_confirmation: true,
    }
}

#[test]
fn runtime_recovery_reanalyzes_and_reverts_without_touching_input() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let engine = Engine::new(temp.path(), "unsupported-node")?;
    let root = fixture("unsupported-node");
    let original = fs::read(root.join(".nvmrc"))?;
    assert!(inspect(&root).is_err());
    let patch = engine.propose(
        &root,
        "fixture",
        &edit("update_runtime", "node", "22"),
        &Redactor::new(&[]),
    )?;
    assert!(patch.automatic);
    let work = engine.apply(&patch.id, &root)?;
    let repaired = inspect(&work)?;
    assert!(repaired.runnable);
    assert_eq!(repaired.version.as_deref(), Some("22"));
    // Static analysis alone does not establish a successful Docker rebuild.
    assert_eq!(engine.get(&patch.id)?.verification, "unverified");
    engine.revert(&patch.id)?;
    assert!(!work.exists());
    assert_eq!(fs::read(root.join(".nvmrc"))?, original);
    assert!(!root.join("capsule.yaml").exists());
    Ok(())
}

#[test]
fn package_script_port_and_workdir_derive_new_plans() -> Result<()> {
    let temp = tempfile::tempdir()?;
    for (name, change) in [
        (
            "incorrect-script",
            edit("update_start_command", "start", "npm start"),
        ),
        ("incorrect-port", edit("update_port", "port", "9011")),
        (
            "docker-workdir",
            edit("update_generated_dockerfile", "workdir", "."),
        ),
    ] {
        let engine = Engine::new(temp.path(), name)?;
        let root = fixture(name);
        let before = inspect(&root)?;
        let patch = engine.propose(&root, "fixture", &change, &Redactor::new(&[]))?;
        assert!(patch.automatic);
        let work = engine.apply(&patch.id, &root)?;
        let after = inspect(&work)?;
        assert!(after.runnable);
        match name {
            "incorrect-script" => {
                assert_eq!(before.start.as_deref(), Some("npm run nonexistent"));
                assert_eq!(after.start.as_deref(), Some("npm start"));
            }
            "incorrect-port" => {
                assert_eq!(before.internal_port, Some(3000));
                assert_eq!(after.internal_port, Some(9011));
            }
            _ => {
                assert!(fs::read_to_string(work.join("Dockerfile"))?.ends_with("WORKDIR /app\n"));
                assert!(
                    fs::read_to_string(root.join("Dockerfile"))?.contains("WORKDIR /incorrect")
                );
            }
        }
        engine.revert(&patch.id)?;
    }
    Ok(())
}

#[test]
fn blockers_needing_human_review_are_identified() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let engine = Engine::new(temp.path(), "blockers")?;
    let root = fixture("missing-python-dependency");
    let patch = engine.propose(
        &root,
        "fixture",
        &edit("add_dependency", "humanize", "4.11.0"),
        &Redactor::new(&[]),
    )?;
    assert!(!patch.automatic);
    assert!(patch.diff.contains("+humanize==4.11.0"));
    let root = fixture("postgres-localhost");
    let plan = inspect(&root)?;
    assert!(
        plan.infrastructure
            .iter()
            .any(|f| f.kind.is_some_and(|k| k.name() == "postgres"))
    );
    assert!(fs::read_to_string(root.join("server.js"))?.contains("\"localhost\""));
    let service = engine.propose(
        &root,
        "fixture",
        &edit("configure_managed_service", "postgres", "17"),
        &Redactor::new(&[]),
    )?;
    assert!(!service.automatic);
    let missing = inspect(&fixture("missing-env"))?;
    assert!(
        missing
            .environment
            .get("APP_MESSAGE")
            .is_some_and(|v| v.required)
    );
    let bad = fixture("invalid-package");
    assert!(inspect(&bad).is_err());
    assert!(
        engine
            .propose(
                &bad,
                "fixture",
                &edit("update_port", "port", "8080"),
                &Redactor::new(&[])
            )
            .is_err()
    );
    Ok(())
}
