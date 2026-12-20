use anyhow::Result;
use capsule_context::Redactor;
use capsule_core::project_tests::{TestCommand, TestResult};
use capsule_patches::{Change, Engine, Proposal};
use std::fs;

fn edit(port: &str) -> Proposal {
    Proposal {
        category: "port_conflict".into(),
        summary: "Adjust port".into(),
        evidence: vec![],
        changes: vec![Change {
            kind: "update_port".into(),
            target: "port".into(),
            value: port.into(),
            original: String::new(),
        }],
        requires_confirmation: true,
    }
}

#[test]
fn validated_chain_exports_against_original_not_intermediate_versions() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("site");
    fs::create_dir(&root)?;
    fs::write(root.join("index.html"), "<title>Tests</title>")?;
    let engine = Engine::new(&temp.path().join("private"), "site")?;
    let r = Redactor::new(&[]);
    let a = engine.propose(&root, "fixture", &edit("8044"), &r)?;
    assert_eq!(a.stage, "Validated");
    let work = engine.apply(&a.id, &root)?;
    assert_eq!(engine.get(&a.id)?.stage, "Applied");
    let b = engine.propose(&work, "fixture", &edit("8055"), &r)?;
    assert!(
        engine
            .export_sequence(&[a.id.clone(), b.id.clone()], &root)
            .is_err()
    );
    engine.apply(&b.id, &work)?;
    assert!(
        engine
            .original(&b.id, &work, "capsule.yaml")?
            .contains("8044")
    );
    assert!(engine.original(&b.id, &work, "../index.html").is_err());
    let diff = engine.export_sequence(&[a.id.clone(), b.id.clone()], &root)?;
    assert!(diff.contains("8055") && !diff.contains("8044"));
    assert_eq!(diff.matches("diff --git").count(), 1);
    assert!(!root.join("capsule.yaml").exists());
    assert!(
        engine
            .export_sequence(&[b.id.clone(), a.id.clone()], &root)
            .is_err()
    );
    assert!(
        engine
            .export_sequence(&[a.id.clone(), a.id.clone()], &root)
            .is_err()
    );
    fs::write(root.join("index.html"), "changed")?;
    assert!(engine.export_sequence(&[a.id, b.id], &root).is_err());
    Ok(())
}

#[test]
fn rejection_and_verification_outcomes_are_independent_of_writes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("site");
    fs::create_dir(&root)?;
    fs::write(root.join("index.html"), "content")?;
    let engine = Engine::new(&temp.path().join("private"), "site")?;
    let r = Redactor::new(&[]);
    let id = engine.propose(&root, "fixture", &edit("8044"), &r)?.id;
    engine.reject(&id)?;
    assert_eq!(engine.get(&id)?.stage, "Rejected");
    assert!(engine.apply(&id, &root).is_err());
    let id = engine.propose(&root, "fixture", &edit("9001"), &r)?.id;
    engine.apply(&id, &root)?;
    assert!(engine.reject(&id).is_err());
    engine.record_checks(&id, Some(true), None, None, &[])?;
    assert_eq!(engine.get(&id)?.stage, "Build passed");
    assert!(
        engine
            .record_checks(&id, Some(true), Some(true), Some(true), &[])
            .is_err()
    );
    let result = TestResult {
        test: TestCommand {
            tool: "npm".into(),
            command: "npm test".into(),
            script: Some("private-script".into()),
            memory: 512 << 20,
            cpu: 1.0,
            pids: 256,
            services: vec![],
            fingerprint: "test".into(),
        },
        duration_ms: 107,
        passed: false,
        exit_code: 1,
        output: "private-output".into(),
    };
    engine.record_checks(&id, Some(true), Some(true), Some(false), &[result])?;
    assert_eq!(engine.get(&id)?.stage, "Failed");
    let saved = serde_json::to_string(&engine.get(&id)?)?;
    assert!(!saved.contains("private-script") && !saved.contains("private-output"));
    engine.record_checks(&id, Some(true), Some(true), None, &[])?;
    assert_eq!(engine.get(&id)?.stage, "Verified");
    engine.revert(&id)?;
    assert_eq!(engine.get(&id)?.stage, "Reverted");
    engine.apply(&id, &root)?;
    assert_eq!(engine.get(&id)?.stage, "Applied");
    assert_eq!(engine.get(&id)?.http, None);
    Ok(())
}
