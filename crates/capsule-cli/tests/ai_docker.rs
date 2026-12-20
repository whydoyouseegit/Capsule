//! Real Docker, HTTP and Capsule CLI. Only the Ollama protocol is simulated.
//! Run serially on an isolated Docker daemon. This does not test real inference.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, process::Command, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    time::timeout,
};

const MODEL: &str = "capsule-test-repair";
const PRIVATE: &str = "test-only-excluded-file-sentinel";

// Parse complete HTTP requests, including bodies split across TCP packets.
async fn request(socket: &mut TcpStream) -> Result<(String, Value)> {
    let mut reader = BufReader::new(socket.take(512 * 1024));
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    let route = line
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ");
    let mut size = 0;
    loop {
        line.clear();
        ensure!(
            reader.read_line(&mut line).await? > 0,
            "Incomplete HTTP headers"
        );
        if line == "\r\n" {
            break;
        }
        if let Some((header, value)) = line.split_once(':') {
            ensure!(
                !header.eq_ignore_ascii_case("authorization"),
                "Unexpected credentials"
            );
            if header.eq_ignore_ascii_case("content-length") {
                size = value.trim().parse()?
            }
        }
    }
    ensure!(size <= 256 * 1024, "Unexpected prompt size");
    let mut body = vec![0; size];
    reader.read_exact(&mut body).await?;
    let data = if size == 0 {
        Value::Null
    } else {
        serde_json::from_slice(&body)?
    };
    Ok((route, data))
}

fn mock_repair() -> Value {
    json!({
        "category":"incorrect_start_command",
        "summary":"Select the existing start script.",
        "evidence":["capsule.yaml requests nonexistent. package.json defines start."],
        "requires_confirmation":true,
        "changes":[{"type":"update_start_command","target":"start","value":"npm run start","original":""}]
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Preview,
    Startup,
    Runtime,
}

async fn mock_ollama(listener: TcpListener, scenario: Scenario) -> Result<()> {
    for _ in 0..8 {
        let (mut socket, _) = listener.accept().await?;
        let (route, body) = timeout(Duration::from_secs(5), request(&mut socket)).await??;
        let reply = match route.as_str() {
            "GET /api/tags" => json!({"models":[{"name":MODEL}]}),
            "POST /api/show" => {
                assert_eq!(body["model"], MODEL);
                json!({"model_info":{"general.architecture":"test-only"}})
            }
            "POST /api/chat" => {
                assert_eq!(body["model"], MODEL);
                assert_eq!(body["stream"], false);
                assert_eq!(body["format"]["additionalProperties"], false);
                let prompt = body["messages"][0]["content"]
                    .as_str()
                    .context("Missing repair prompt")?;
                ensure!(
                    prompt.contains("package.json"),
                    "Missing failed script evidence"
                );
                ensure!(
                    !prompt.contains(PRIVATE),
                    "An excluded file reached the provider"
                );
                let proposal = match scenario {
                    Scenario::Startup => {
                        ensure!(
                            prompt.contains("Check HTTP readiness")
                                && prompt.contains("nonexistent"),
                            "Expected a startup failure after a successful Docker build"
                        );
                        mock_repair()
                    }
                    Scenario::Runtime => {
                        ensure!(
                            prompt.contains(">=999"),
                            "Expected runtime constraint evidence"
                        );
                        json!({"category":"runtime_mismatch","summary":"Use supported Node.js 22.","evidence":[".nvmrc requests a runtime newer than the supported range."],"requires_confirmation":true,"changes":[{"type":"update_runtime","target":"node","value":"22","original":""}]})
                    }
                    Scenario::Preview => {
                        json!({"summary":"Inspect the configured start script.","evidence":["capsule.yaml"]})
                    }
                };
                json!({"model":MODEL,"done":true,"message":{"role":"assistant","content":proposal.to_string()}})
            }
            _ => bail!("Unexpected mock HTTP route"),
        };
        let body = reply.to_string();
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(reply.as_bytes()).await?;
        socket.shutdown().await?;
        if route == "POST /api/chat" {
            return Ok(());
        }
    }
    bail!("Expected one repair proposal")
}

struct App {
    root: tempfile::TempDir,
    name: String,
    cleanup: bool,
}
impl App {
    fn cli(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cap"));
        cmd.env("CAPSULE_HOME", self.root.path().join("state"))
            .env("CI", "1")
            .arg("--json");
        cmd
    }
    async fn result(&self, args: &[&str]) -> Result<Value> {
        let mut cmd = self.cli();
        cmd.args(args);
        let out = tokio::process::Command::from(cmd).output().await?;
        let value: Value =
            serde_json::from_slice(&out.stdout).context("Expected one JSON response")?;
        ensure!(
            out.status.success() && value["ok"] == true,
            "Capsule failed: {value}"
        );
        Ok(value["result"].clone())
    }
}
impl Drop for App {
    fn drop(&mut self) {
        if self.cleanup {
            let _ = self.cli().args(["rm", &self.name]).output();
        }
    }
}

fn inventory() -> Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for kind in ["container", "network", "image"] {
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
        ensure!(out.status.success(), "Cannot inspect Docker inventory");
        ids.extend(
            String::from_utf8(out.stdout)?
                .lines()
                .map(|id| format!("{kind}/{id}")),
        );
    }
    Ok(ids)
}

const ORIGINALS: [(&str, &str); 4] = [
    (
        "package.json",
        include_str!("../../../tests/fixtures/ai/incorrect-script/package.json"),
    ),
    (
        "server.js",
        include_str!("../../../tests/fixtures/ai/incorrect-script/server.js"),
    ),
    (
        "capsule.yaml",
        include_str!("../../../tests/fixtures/ai/incorrect-script/capsule.yaml"),
    ),
    (".env", PRIVATE),
];

const RUNTIME: [(&str, &str); 4] = [
    (
        "package.json",
        include_str!("../../../tests/fixtures/ai/unsupported-node/package.json"),
    ),
    (
        "server.js",
        include_str!("../../../tests/fixtures/ai/unsupported-node/server.js"),
    ),
    (
        ".nvmrc",
        include_str!("../../../tests/fixtures/ai/unsupported-node/.nvmrc"),
    ),
    (".env", PRIVATE),
];

async fn setup(scenario: Scenario) -> Result<(App, tokio::task::JoinHandle<Result<()>>)> {
    let app = App {
        root: tempfile::tempdir()?,
        cleanup: scenario == Scenario::Startup,
        name: format!("repair-{}", std::process::id()),
    };
    let project = app.root.path().join("project");
    fs::create_dir(&project)?;
    for (name, data) in if scenario == Scenario::Runtime {
        RUNTIME
    } else {
        ORIGINALS
    } {
        fs::write(project.join(name), data)?;
    }
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = format!("http://{}", listener.local_addr()?);
    let server = tokio::spawn(mock_ollama(listener, scenario));
    app.result(&[
        "ai",
        "setup",
        "--provider",
        "ollama",
        "--endpoint",
        &endpoint,
        "--model",
        MODEL,
        "--auth",
        "none",
        "--no-stream",
        "--local-only",
        "--timeout",
        "5",
    ])
    .await?;
    Ok((app, server))
}

// Keep the protocol and redaction checks runnable without Docker or model weights.
#[tokio::test]
async fn mock_provider_reviews_an_isolated_dry_run() -> Result<()> {
    let (app, server) = setup(Scenario::Preview).await?;
    let project = app.root.path().join("project");
    let result = app
        .result(&[
            "run",
            project.to_str().context("Test path")?,
            "--ai",
            "--local-only",
            "--dry-run",
            "--no-history",
        ])
        .await?;
    timeout(Duration::from_secs(5), server).await???;
    assert_eq!(result["ai"]["proposal"]["category"], "analysis");
    assert_eq!(result["ai"]["proposal"]["changes"], json!([]));
    assert_eq!(app.result(&["ai", "history"]).await?, json!([]));
    Ok(())
}

// Check the same synthetic repair against Capsule policy and deterministic
// detection independently of a daemon. This does not claim a successful build.
#[tokio::test]
async fn mock_repair_changes_the_private_plan_and_reverts() -> Result<()> {
    let app = App {
        root: tempfile::tempdir()?,
        name: "repair".into(),
        cleanup: false,
    };
    let project = app.root.path().join("project");
    fs::create_dir(&project)?;
    for (name, data) in ORIGINALS {
        fs::write(project.join(name), data)?;
    }
    let snapshot = app.root.path().join("snapshot");
    capsule_core::source::copy_tree(&project, &snapshot, None, false)?;
    let engine = capsule_patches::Engine::new(&app.root.path().join("isolated"), &app.name)?;
    let proposal = capsule_patches::parse(&mock_repair().to_string())?;
    let patch = engine.propose(
        &snapshot,
        "operation",
        &proposal,
        &capsule_context::Redactor::new(&[]),
    )?;
    assert!(patch.automatic);
    let work = engine.apply(&patch.id, &snapshot)?;
    let plan = app
        .result(&["run", work.to_str().context("Test path")?, "--dry-run"])
        .await?;
    assert_eq!(plan["project"]["start"], "npm run start", "{plan}");
    assert_eq!(engine.get(&patch.id)?.verification, "unverified");
    engine.revert(&patch.id)?;
    assert!(!work.exists());
    for (name, data) in ORIGINALS {
        assert_eq!(fs::read_to_string(project.join(name))?, data)
    }
    Ok(())
}

// Exercise automatic rollback without touching a running daemon. The initial
// .nvmrc fails static detection. Only the repaired copy reaches Docker preflight.
#[tokio::test]
async fn mock_runtime_repair_rolls_back_when_docker_is_unavailable() -> Result<()> {
    let (app, server) = setup(Scenario::Runtime).await?;
    let project = app.root.path().join("project");
    let missing = if cfg!(windows) {
        format!("npipe:////./pipe/capsule-absent-{}", uuid::Uuid::new_v4())
    } else {
        format!("unix://{}", app.root.path().join("missing.sock").display())
    };
    let mut cmd = app.cli();
    cmd.env("DOCKER_HOST", missing)
        .env_remove("DOCKER_CONTEXT")
        .env("PATH", "")
        .arg("run")
        .arg(&project)
        .args([
            "--name",
            &app.name,
            "--ai",
            "--auto-fix",
            "--max-attempts",
            "2",
            "--yes",
            "--offline",
            "--no-history",
            "--no-migrations",
            "--temporary-env",
            "-d",
        ]);
    let out = tokio::process::Command::from(cmd).output().await?;
    let response: Value = serde_json::from_slice(&out.stdout)?;
    assert!(!out.status.success());
    assert_eq!(
        response["result"]["failure"]["stage"], "Check requirements",
        "{response}"
    );
    timeout(Duration::from_secs(5), server).await???;
    let patches = app.result(&["patches", &app.name]).await?;
    assert_eq!(patches.as_array().map(Vec::len), Some(1));
    let patch = &patches[0];
    assert_eq!(patch["automatic"], true);
    assert_eq!(patch["status"], "reverted");
    assert_eq!(patch["verification"], "failed");
    assert_eq!(response["result"]["rolled_back"], json!([patch["id"]]));
    assert_eq!(fs::read_dir(&project)?.count(), RUNTIME.len());
    for (name, data) in RUNTIME {
        assert_eq!(fs::read_to_string(project.join(name))?, data)
    }
    Ok(())
}

#[tokio::test]
#[ignore = "Requires Docker Engine 28+, Node and Python images. Mock AI only"]
async fn mock_proposal_recovers_a_real_failed_docker_launch() -> Result<()> {
    let before = inventory()?;
    let (mut app, server) = setup(Scenario::Startup).await?;
    let project = app.root.path().join("project");
    let port = TcpListener::bind("127.0.0.1:0")
        .await?
        .local_addr()?
        .port()
        .to_string();
    let result = app
        .result(&[
            "run",
            project.to_str().context("Invalid test path")?,
            "--name",
            &app.name,
            "--port",
            &port,
            "--ai",
            "--auto-fix",
            "--max-attempts",
            "2",
            "--local-only",
            "--yes",
            "-d",
            "--no-migrations",
            "--no-history",
            "--temporary-env",
        ])
        .await?;
    timeout(Duration::from_secs(5), server).await???;
    assert_eq!(result["status"], "RUNNING");
    let report = &result["recovery"];
    assert_eq!(report["attempts"], 2);
    assert_eq!(report["build"], "passed");
    assert_eq!(report["readiness"], "passed");
    assert_eq!(report["source_changed"], false);
    let http = Command::new("curl")
        .args([
            "--noproxy",
            "*",
            "-fsS",
            "--max-time",
            "8",
            &format!("http://127.0.0.1:{port}/"),
        ])
        .output()?;
    ensure!(http.status.success(), "HTTP probe failed after recovery");
    assert_eq!(http.stdout, b"Ready");
    let patches = app.result(&["patches", &app.name]).await?;
    assert_eq!(patches.as_array().map(Vec::len), Some(1));
    let patch = &patches[0];
    assert_eq!(report["patches"], json!([patch["id"]]));
    assert_eq!(patch["automatic"], true);
    assert_eq!(patch["status"], "applied");
    assert_eq!(patch["verification"], "passed");
    assert_eq!(patch["files"], json!(["capsule.yaml"]));
    assert!(
        patch["diff"]
            .as_str()
            .is_some_and(|s| s.contains("npm run start"))
    );
    assert!(!patches.to_string().contains(PRIVATE));
    assert_eq!(fs::read_dir(&project)?.count(), ORIGINALS.len());
    for (name, data) in ORIGINALS {
        assert_eq!(fs::read_to_string(project.join(name))?, data)
    }
    app.result(&["remove", &app.name]).await?;
    app.cleanup = false;
    assert_eq!(inventory()?, before);
    Ok(())
}
