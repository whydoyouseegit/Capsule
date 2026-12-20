//! Live integration suite. Run serially on a dedicated local Linux Docker daemon.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
};

struct TestApp {
    home: tempfile::TempDir,
    port: String,
    name: String,
}
impl TestApp {
    fn new(name: &str) -> Result<Self> {
        let addr = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?;
        Ok(Self {
            home: tempfile::tempdir()?,
            port: addr.port().to_string(),
            name: format!("test-{name}-{}", std::process::id()),
        })
    }
    fn cli(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_capsule"));
        cmd.env("CAPSULE_HOME", self.home.path())
            .env("CI", "1")
            .arg("--json");
        cmd
    }
    fn launch(&self, name: &str) -> Command {
        let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name);
        let mut cmd = self.cli();
        cmd.arg("run").arg(path).args([
            "-yd",
            "--name",
            &self.name,
            "--port",
            &self.port,
            "--temporary-env",
        ]);
        cmd
    }
    fn action(&self, action: &str) -> Result<Value> {
        let out = self.cli().args([action, &self.name]).output()?;
        ensure!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        Ok(serde_json::from_slice::<Value>(&out.stdout)?["result"].clone())
    }
}
impl Drop for TestApp {
    fn drop(&mut self) {
        let _ = self.cli().args(["rm", &self.name]).output();
    }
}

fn owned(kind: &str) -> Result<BTreeSet<String>> {
    let mut cmd = Command::new("docker");
    cmd.args([
        kind,
        "ls",
        "--quiet",
        "--filter",
        "label=io.capsule.instance",
    ]);
    if kind == "container" {
        cmd.arg("--all");
    }
    let out = cmd.output()?;
    ensure!(out.status.success(), "Need Docker for resource checks");
    Ok(String::from_utf8(out.stdout)?
        .lines()
        .map(str::to_owned)
        .collect())
}
fn snapshot() -> Result<Vec<BTreeSet<String>>> {
    ["container", "network", "image"]
        .iter()
        .map(|kind| owned(kind))
        .collect()
}

#[test]
#[ignore = "Requires Docker Engine 28+ and access to official Python images"]
fn lifecycle_and_cleanup() -> Result<()> {
    let before = snapshot()?;
    for name in ["static", "dockerfile", "compose"] {
        let app = TestApp::new(name)?;
        let out = app.launch(name).output()?;
        ensure!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert_eq!(app.action("status")?["status"], "RUNNING");
        let probe = Command::new("curl")
            .args([
                "--noproxy",
                "*",
                "-fsS",
                "--max-time",
                "8",
                &format!("http://127.0.0.1:{}/", app.port),
            ])
            .output()?;
        ensure!(probe.status.success(), "Loopback HTTP check failed");
        if name != "compose" {
            assert!(String::from_utf8(probe.stdout)?.contains("Capsule HTTP check"));
        }
        assert_eq!(app.action("stop")?["status"], "STOPPED");
        assert_eq!(app.action("start")?["status"], "RUNNING");
        assert_eq!(app.action("restart")?["status"], "RUNNING");
        app.action("logs")?;
        app.action("rm")?;
        assert_eq!(snapshot()?, before);
    }
    Ok(())
}

#[test]
#[ignore = "Requires Docker Engine and registry access"]
fn failed_build_removes_only_new_resources() -> Result<()> {
    let before = snapshot()?;
    let app = TestApp::new("failure")?;
    let out = app.launch("failed-build").output()?;
    assert!(!out.status.success());
    let json: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(json["error"]["code"], "E_BUILD", "{json}");
    assert!(
        json["stages"]
            .as_array()
            .context("stages")?
            .iter()
            .any(|s| s["stage"] == "Prepare isolation" && s["state"] == "completed")
    );
    assert_eq!(snapshot()?, before);
    Ok(())
}

#[test]
#[ignore = "Requires Docker for a real launch preflight"]
fn launch_refuses_missing_values_and_busy_port() -> Result<()> {
    let before = snapshot()?;
    let app = TestApp::new("refused")?;
    let missing = app.launch("missing").output()?;
    let error: Value = serde_json::from_slice(&missing.stdout)?;
    assert_eq!(error["error"]["code"], "E_ENV");
    let _listener = TcpListener::bind(format!("127.0.0.1:{}", app.port))?;
    let conflict = app.launch("static").output()?;
    let error: Value = serde_json::from_slice(&conflict.stdout)?;
    assert_eq!(error["error"]["code"], "E_PORT");
    assert_eq!(snapshot()?, before);
    Ok(())
}

#[cfg(unix)]
#[test]
#[ignore = "Requires a Unix host, Docker Engine and SIGINT"]
fn interrupted_startup_cleans_up() -> Result<()> {
    use std::{
        process::Stdio,
        thread::sleep,
        time::{Duration, Instant},
    };
    let before = snapshot()?;
    let app = TestApp::new("interrupt")?;
    let mut child = app.launch("interrupt").stdout(Stdio::piped()).spawn()?;
    let started = Instant::now();
    loop {
        if owned("container")?.len() >= before[0].len() + 2 {
            break;
        }
        ensure!(child.try_wait()?.is_none(), "Child exited before startup");
        if started.elapsed().as_secs() > 180 {
            child.kill()?;
            child.wait()?;
            anyhow::bail!("Container creation timed out");
        }
        sleep(Duration::from_millis(150));
    }
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()?;
    ensure!(status.success(), "Could not send SIGINT");
    let out = child.wait_with_output()?;
    assert_eq!(
        out.status.code(),
        Some(130),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert_eq!(snapshot()?, before);
    Ok(())
}

#[test]
#[ignore = "Requires Docker and package registries"]
fn framework_readiness() -> Result<()> {
    for name in ["express", "vite", "fastapi", "flask"] {
        let app = TestApp::new(name)?;
        let out = app.launch(name).output()?;
        ensure!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert_eq!(app.action("status")?["status"], "RUNNING");
        app.action("rm")?;
    }
    Ok(())
}

fn http(port: &str, path: &str) -> Result<String> {
    let data = Command::new("curl")
        .args([
            "--noproxy",
            "*",
            "-fsS",
            "--max-time",
            "20",
            &format!("http://127.0.0.1:{port}{path}"),
        ])
        .output()?;
    ensure!(data.status.success(), "HTTP request failed");
    Ok(String::from_utf8(data.stdout)?)
}
fn launch_json(mut cmd: Command) -> Result<Value> {
    let out = cmd.output()?;
    let body: Value = serde_json::from_slice(&out.stdout)?;
    ensure!(out.status.success(), "{}", body["error"]);
    Ok(body["result"].clone())
}

#[test]
#[ignore = "Requires Docker and the reviewed framework and service images"]
fn managed_applications_use_real_services() -> Result<()> {
    for (fixture, proof) in [
        ("express-postgres", "capsule_app"),
        ("express-redis", "PONG"),
        ("flask-mysql", "capsule_app"),
        ("fastapi-postgres", "capsule_app"),
        ("nextjs-postgres", "PostgreSQL connected"),
        ("nextjs-postgres-redis", "Redis"),
        ("prisma", "capsule_app"),
        ("compose-services", "Directory listing"),
    ] {
        let app = TestApp::new(fixture)?;
        let mut launch = app.launch(fixture);
        launch.arg("--auto-services");
        if fixture == "prisma" {
            launch.arg("--migrate");
        }
        let result = launch_json(launch)?;
        ensure!(
            http(&app.port, "/")?.contains(proof),
            "Missing live result for {fixture}"
        );
        let services = result["deployment"]["services"]
            .as_array()
            .context("No service metadata")?;
        assert!(!services.is_empty());
        for s in services {
            let id = s["container_id"].as_str().context("Service ID")?;
            let out = Command::new("docker").args(["inspect", id]).output()?;
            let c: Value = serde_json::from_slice(&out.stdout)?;
            let host = &c[0]["HostConfig"];
            assert_eq!(host["Privileged"], false);
            assert!(
                host["PortBindings"]
                    .as_object()
                    .is_none_or(|m| m.is_empty())
            );
            assert!(
                host["CapDrop"]
                    .as_array()
                    .is_some_and(|v| v.iter().any(|x| x == "ALL"))
            );
            assert!(
                host["SecurityOpt"]
                    .to_string()
                    .contains("no-new-privileges")
            );
            let logs = app.action("logs")?.to_string();
            let mut cmd = app.cli();
            cmd.args([
                "service",
                "logs",
                &app.name,
                s["spec"]["kind"].as_str().context("kind")?,
            ]);
            let service_logs = launch_json(cmd)?.to_string();
            for pair in c[0]["Config"]["Env"].as_array().context("Env")? {
                if let Some((key, value)) = pair.as_str().and_then(|v| v.split_once('='))
                    && value.len() >= 32
                    && (key.contains("PASSWORD") || key.contains("AUTH"))
                {
                    assert!(
                        !logs.contains(value)
                            && !service_logs.contains(value)
                            && !result.to_string().contains(value)
                    );
                }
            }
        }
        if fixture == "express-postgres" {
            assert!(http(&app.port, "/?write=message")?.contains("\"notes\":1"));
            let before = app.action("status")?;
            app.action("restart")?;
            let after = app.action("status")?;
            assert_eq!(
                before["deployment"]["services"],
                after["deployment"]["services"]
            );
            assert!(http(&app.port, "/")?.contains("\"notes\":1"));
        }
        app.action("rm")?;
        for s in services {
            if let Some(volume) = s["volume"].as_str() {
                let out = Command::new("docker")
                    .args(["volume", "inspect", volume])
                    .output()?;
                ensure!(out.status.success(), "Persistent volume removed");
                let data: Value = serde_json::from_slice(&out.stdout)?;
                assert_eq!(
                    data[0]["Labels"]["io.capsule.instance"],
                    result["deployment"]["id"]
                );
                assert_eq!(data[0]["Labels"]["io.capsule.operation"], s["operation"]);
                ensure!(
                    Command::new("docker")
                        .args(["volume", "rm", volume])
                        .output()?
                        .status
                        .success(),
                    "Could not clean test volume"
                );
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "Requires PostgreSQL and a local Docker Engine"]
fn failed_migration_preserves_data_and_removes_containers() -> Result<()> {
    let before = snapshot()?;
    let app = TestApp::new("migration")?;
    let output = app.launch("failed-migration").arg("--migrate").output()?;
    let response: Value = serde_json::from_slice(&output.stdout)?;
    assert!(!output.status.success());
    assert_eq!(response["error"]["code"], "E_MIGRATION", "{response}");
    assert_eq!(before, snapshot()?);
    let retained = capsule_core::store::Store::at(app.home.path().into())?.retained()?;
    assert_eq!(retained.len(), 1);
    assert!(
        Command::new("docker")
            .args(["volume", "inspect", &retained[0]])
            .output()?
            .status
            .success()
    );
    Ok(())
}

#[test]
#[ignore = "Requires a local Docker Engine and the Python relay image"]
fn concurrent_creation_and_offline_image_reuse() -> Result<()> {
    let app = TestApp::new("race")?;
    let mut first = app.launch("static");
    let mut second = app.launch("static");
    let a = std::thread::spawn(move || first.output());
    let b = second.output()?;
    let a = a
        .join()
        .map_err(|_| anyhow::anyhow!("launch thread failed"))??;
    assert_ne!(a.status.success(), b.status.success());
    let clone = TestApp::new("offline")?;
    let mut cmd = clone.launch("static");
    cmd.arg("--offline");
    let result = launch_json(cmd)?;
    assert_eq!(result["deployment"]["image_owned"], false);
    assert!(http(&clone.port, "/")?.contains("Capsule HTTP check"));
    clone.action("rm")?;
    assert!(http(&app.port, "/")?.contains("Capsule HTTP check"));
    Ok(())
}

#[test]
#[ignore = "Requires Docker with Python and Redis"]
fn service_edits_keep_the_existing_network_and_require_purge_consent() -> Result<()> {
    let app = TestApp::new("edit")?;
    let first = launch_json(app.launch("static"))?;
    let mut add = app.cli();
    add.args(["service", "add", &app.name, "redis:7", "--yes"]);
    let added = launch_json(add)?;
    assert_eq!(
        first["deployment"]["network_id"],
        added["deployment"]["network_id"]
    );
    let service = &added["deployment"]["services"][0];
    let volume = service["volume"].as_str().context("missing Redis volume")?;
    for action in ["stop", "start", "restart", "status", "logs", "connect"] {
        let mut cmd = app.cli();
        cmd.args(["service", action, &app.name, "redis"]);
        launch_json(cmd)?;
    }
    let denied = app
        .cli()
        .args(["rm", &app.name, "--purge-data", "--yes"])
        .output()?;
    assert!(!denied.status.success());
    assert_eq!(app.action("status")?["status"], "RUNNING");
    let mut remove = app.cli();
    remove.args(["service", "remove", &app.name, "redis", "--yes"]);
    let result = launch_json(remove)?;
    assert_eq!(result["deployment"]["services"], serde_json::json!([]));
    assert_eq!(
        result["deployment"]["network_id"],
        first["deployment"]["network_id"]
    );
    assert!(http(&app.port, "/")?.contains("Capsule HTTP check"));
    let owned: Value = serde_json::from_slice(
        &Command::new("docker")
            .args(["volume", "inspect", volume])
            .output()?
            .stdout,
    )?;
    assert_eq!(
        owned[0]["Labels"]["io.capsule.operation"],
        service["operation"]
    );
    Ok(())
}

#[test]
#[ignore = "Requires Docker and the MariaDB, MongoDB and Valkey images"]
fn extended_services_require_authenticated_probes() -> Result<()> {
    for kind in ["valkey", "mariadb", "mongodb"] {
        let app = TestApp::new(kind)?;
        let mut launch = app.launch("static");
        launch.args(["--service", kind]);
        let result = launch_json(launch)?;
        assert_eq!(result["deployment"]["services"][0]["initialized"], true);
        let mut restart = app.cli();
        restart.args(["service", "restart", &app.name, kind]);
        let state = launch_json(restart)?;
        assert_eq!(state["status"], "Running");
        app.action("rm")?;
    }
    Ok(())
}
