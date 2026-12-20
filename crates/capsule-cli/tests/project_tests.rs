use anyhow::{Result, ensure};
use capsule_core::{
    source::Origin,
    store::{Instance, Status, Store},
};
use capsule_runtime::Deployment;
use serde_json::Value;
use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/project-tests")
}

fn cli(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cap"));
    cmd.env("CAPSULE_HOME", home).env("CI", "1").arg("--json");
    cmd
}

#[test]
fn list_and_declined_tests_need_no_docker_credentials_or_host_execution() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("home");
    let source = temp.path().join("project");
    capsule_core::source::copy_tree(&fixture(), &source, None, false)?;
    let plan = capsule_core::project_tests::inspect(&source, "sample", None)?;
    let deployment = Deployment::new("fixture".into(), "test".into(), &plan)?;
    let store = Store::at(home.clone())?;
    store.save(&Instance {
        name: "sample".into(),
        origin: Origin {
            source: source.display().to_string(),
            path: ".".into(),
            repository_url: None,
            commit: None,
        },
        runtime: plan.runtime(),
        framework: None,
        launch: None,
        config: None,
        created_at: 0,
        started_at: None,
        status: Status::Stopped,
        environment: plan.environment,
        keys: vec![],
        persisted: false,
        url: deployment.url(),
        deployment,
    })?;
    let list = cli(&home)
        .args(["test", "sample", "--list", "--offline"])
        .output()?;
    let value: Value = serde_json::from_slice(&list.stdout)?;
    assert!(list.status.success(), "{value}");
    assert_eq!(value["result"]["tests"][0]["command"], "npm test");
    let declined = cli(&home).args(["test", "sample"]).output()?;
    assert!(!declined.status.success());
    assert!(String::from_utf8(declined.stdout)?.contains("approval"));
    fs::write(
        source.join("package.json"),
        r#"{"name":"sample","scripts":{"start":"node server.js"}}"#,
    )?;
    let empty = cli(&home).args(["test", "sample"]).output()?;
    assert!(empty.status.success());
    assert!(String::from_utf8(empty.stdout)?.contains("No tests detected"));
    for flags in [
        ["test", "sample", "--watch"],
        ["test", "sample", "--invalid"],
    ] {
        assert!(!cli(&home).args(flags).output()?.status.success());
    }
    Ok(())
}

#[test]
#[ignore = "Requires Docker Engine 28+, official Node.js and PostgreSQL images, and npm registry access"]
fn disposable_database_receives_no_application_data_or_runtime_credentials() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let home = temp.path().join("home");
    let source = temp.path().join("site");
    capsule_core::source::copy_tree(&fixture(), &source, None, false)?;
    let env = source.join(".env");
    fs::write(&env, "PRODUCTION_KEY=must-never-reach-the-test\n")?;
    let port = TcpListener::bind(("127.0.0.1", 0))?
        .local_addr()?
        .port()
        .to_string();
    let run = cli(&home)
        .arg("run")
        .arg(&source)
        .args([
            "-yd",
            "--name",
            "test-isolation",
            "--port",
            &port,
            "--temporary-env",
            "--env-file",
        ])
        .arg(env)
        .output()?;
    ensure!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stdout)
    );
    let outcome = (|| -> Result<()> {
        for _ in 0..2 {
            let out = cli(&home)
                .args(["test", "test-isolation", "--yes", "--offline"])
                .output()?;
            let text = String::from_utf8(out.stdout)?;
            ensure!(
                !text.contains("must-never-reach-the-test")
                    && !text.contains("postgresql://capsule_app:"),
                "Test credentials leaked"
            );
            let result: Value = serde_json::from_str(&text)?;
            ensure!(
                out.status.success() && result["result"]["results"][0]["passed"] == true,
                "{text}"
            );
        }
        Ok(())
    })();
    let removed = cli(&home).args(["rm", "test-isolation"]).output()?;
    ensure!(
        removed.status.success(),
        "Failed to remove owned test resources"
    );
    outcome
}
