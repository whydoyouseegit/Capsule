use super::*;

#[tokio::test]
async fn cancelled_job_never_starts_and_times_out_without_a_dashboard() -> Result<()> {
    let token = tokio_util::sync::CancellationToken::new();
    token.cancel();
    let started = std::cell::Cell::new(false);
    let result = management::CANCEL
        .scope(
            token,
            bounded("Suite", 600, async {
                started.set(true);
                Ok(())
            }),
        )
        .await;
    assert!(result.is_err() && !started.get());
    let pending = std::future::pending::<Result<()>>();
    assert!(bounded("Suite", 0, pending).await.is_err());
    Ok(())
}

fn detect_jobs(entries: &[(&str, &str)]) -> Result<Vec<Runner>> {
    let temp = tempfile::tempdir()?;
    for (name, data) in entries {
        fs::write(temp.path().join(name), data)?;
    }
    Ok(runners(temp.path(), &detect::files(temp.path())?)?
        .into_iter()
        .map(|(r, _)| r)
        .collect())
}

#[test]
fn selects_configured_node_runners_without_execution() -> Result<()> {
    let hooks = tempfile::tempdir()?;
    fs::write(
        hooks.path().join("package.json"),
        r#"{"scripts":{"test":"node --test","pretest":"node prepare.js","posttest":"node report.js"}}"#,
    )?;
    let jobs = runners(hooks.path(), &detect::files(hooks.path())?)?;
    assert!(
        jobs[0]
            .1
            .as_deref()
            .is_some_and(|s| s.contains("prepare.js") && s.contains("report.js"))
    );
    let manifest = r#"{"scripts":{"test":"node --test"}}"#;
    for (lock, command) in [
        ("pnpm-lock.yaml", Runner::Pnpm),
        ("yarn.lock", Runner::Yarn),
        ("package-lock.json", Runner::Npm),
    ] {
        assert_eq!(
            detect_jobs(&[("package.json", manifest), (lock, "")])?,
            vec![command]
        );
    }
    assert_eq!(
        detect_jobs(&[
            (
                "package.json",
                r#"{"packageManager":"pnpm@9.0.0","scripts":{"test":"vitest run"}}"#
            ),
            ("yarn.lock", "")
        ])?,
        vec![Runner::Pnpm]
    );
    for (name, runner) in [("jest", Runner::Jest), ("vitest", Runner::Vitest)] {
        let package = serde_json::json!({"devDependencies":{(name):"1.0.0"}}).to_string();
        assert_eq!(
            detect_jobs(&[("package.json", &package), ("app.spec.ts", "")])?,
            vec![runner]
        );
        assert!(detect_jobs(&[("package.json", &package)])?.is_empty());
    }
    Ok(())
}

#[test]
fn python_rust_and_go_follow_project_evidence() -> Result<()> {
    assert_eq!(
        detect_jobs(&[("test_app.py", "from unittest import TestCase")])?,
        vec![Runner::Unittest]
    );
    assert_eq!(
        detect_jobs(&[
            ("app_test.py", "def test_sum(): assert 1 + 1 == 2"),
            ("requirements.txt", "pytest==8.0.0")
        ])?,
        vec![Runner::Pytest]
    );
    assert_eq!(
        detect_jobs(&[
            ("Cargo.toml", "[package]\nname=\"tiny\"\nversion=\"1.0.0\""),
            ("lib.rs", "#[test] fn ok() {}")
        ])?,
        vec![Runner::Cargo]
    );
    assert_eq!(
        detect_jobs(&[("go.mod", "module tiny"), ("tiny_test.go", "package tiny")])?,
        vec![Runner::Go]
    );
    assert!(
        detect_jobs(&[
            ("go.mod", "module demo"),
            ("README.md", "cargo test npm test")
        ])?
        .is_empty()
    );
    Ok(())
}

#[test]
fn rejects_broken_manifests_and_skips_empty_scripts() -> Result<()> {
    assert!(detect_jobs(&[("package.json", "{])")]).is_err());
    assert!(
        detect_jobs(&[(
            "package.json",
            r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#
        )])?
        .is_empty()
    );
    assert!(detect_jobs(&[("package.json", r#"{"scripts":{"test":"  "}}"#)])?.is_empty());
    Ok(())
}

#[test]
fn previews_resource_limits_and_never_uses_persistent_services() -> Result<()> {
    let temp = tempfile::tempdir()?;
    fs::write(
        temp.path().join("package.json"),
        r#"{"name":"tests","scripts":{"start":"node server.js","test":"node --test"}}"#,
    )?;
    fs::write(
        temp.path().join("capsule.yaml"),
        "version: 2\nservices:\n  postgres:\n    persistent: true\nresources:\n  memory: 512M\n  cpu: 2\n",
    )?;
    let plan = inspect(temp.path(), "suite", None)?;
    assert_eq!(plan.configured.len(), 1);
    assert!(!plan.configured[0].persistent);
    let list = commands(temp.path(), &plan, "image")?;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].cpu, 2.0);
    assert_eq!(list[0].memory, 512 << 20);
    assert_eq!(list[0].pids, 256);
    assert!(list[0].services[0].starts_with("postgres:"));
    assert_ne!(list, commands(temp.path(), &plan, "new-image")?);
    fs::write(temp.path().join("changed.js"), "// changed after approval")?;
    assert_ne!(list, commands(temp.path(), &plan, "image")?);
    Ok(())
}
