//! Exercise the real CLI without launching providers, Docker or project code.
use anyhow::{Context, Result};
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
};
use tempfile::{TempDir, tempdir};

struct Lab {
    _temp: TempDir,
    repo: PathBuf,
    state: PathBuf,
}

impl Lab {
    fn new() -> Result<Self> {
        let temp = tempdir()?;
        let repo = temp.path().join("app");
        let state = temp.path().join("capsule");
        fs::create_dir(&repo)?;
        fs::write(
            repo.join("package.json"),
            r#"{"name":"demo","scripts":{"start":"node server.js"}}"#,
        )?;
        fs::write(
            repo.join("server.js"),
            "const password = 'regression-secret-value';\nconsole.log(process.env.CLIENT_ID);\n",
        )?;
        fs::write(repo.join(".env"), "API_KEY=ignored-env-value\n")?;
        fs::write(repo.join(".capsuleignore"), "private.js\n")?;
        fs::write(repo.join("private.js"), "// ignored-app-file")?;
        Ok(Self {
            _temp: temp,
            repo,
            state,
        })
    }
    fn run(&self, args: &[&str], ok: bool) -> Result<Value> {
        let out = Command::new(env!("CARGO_BIN_EXE_cap"))
            .args(args)
            .arg("--json")
            .current_dir(&self.repo)
            .stdin(Stdio::null())
            .env("CI", "1")
            .env("NO_COLOR", "1")
            .env("CAPSULE_HOME", &self.state)
            .env("PATH", "")
            .output()?;
        let stdout = String::from_utf8(out.stdout)?;
        assert!(
            out.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!stdout.contains('\x1b'));
        for hidden in [
            "ignored-env-value",
            "regression-secret-value",
            "ignored-app-file",
        ] {
            assert!(!stdout.contains(hidden));
        }
        let value: Value = serde_json::from_str(&stdout)?;
        assert_eq!(out.status.success(), ok, "{args:?} {value}");
        assert_eq!(value["ok"], ok);
        Ok(value)
    }
}

#[test]
fn offline_analysis_and_markdown_are_read_only() -> Result<()> {
    let lab = Lab::new()?;
    let before = fs::read(lab.repo.join("package.json"))?;
    let docs = lab.repo.parent().context("test root")?.join("report.md");
    let path = docs.to_str().context("test path")?;
    let args = [
        "analyze",
        ".",
        "--offline",
        "--show-context",
        "--context-limit",
        "2048",
        "--output-file",
        path,
    ];
    let out = lab.run(&args, true)?;
    let result = &out["result"];
    assert_eq!(result["facts"]["name"], "demo");
    assert_eq!(result["facts"]["language"], "Node.js");
    assert!(result["ai"].is_null());
    assert!(
        result["context"]["estimated_tokens"]
            .as_u64()
            .is_some_and(|n| n <= 2048)
    );
    let payload = result["context"]["payload"]
        .as_str()
        .context("context payload")?;
    assert!(payload.contains("server.js"));
    assert!(!payload.contains("private.js"));
    let text = fs::read_to_string(&docs)?;
    assert!(text.contains("## Local findings"));
    assert!(!text.contains("ignored-env-value"));
    lab.run(&args, false)?;
    assert_eq!(text, fs::read_to_string(docs)?);
    let explained = lab.run(&["explain-project", ".", "--quiet", "--offline"], true)?;
    assert_eq!(explained["result"]["facts"]["name"], "demo");
    assert_eq!(before, fs::read(lab.repo.join("package.json"))?);
    assert!(!lab.repo.join("capsule.yaml").exists());
    Ok(())
}

#[test]
fn local_only_and_disclosure_guards_run_before_inference() -> Result<()> {
    let lab = Lab::new()?;
    let denied = lab.run(
        &[
            "analyze",
            ".",
            "--provider",
            "codex",
            "--yes",
            "--local-only",
        ],
        false,
    )?;
    assert_eq!(denied["error"]["code"], "E_AI");
    assert!(
        denied["error"]["message"]
            .as_str()
            .is_some_and(|s| s.to_lowercase().contains("local-only"))
    );
    let blocked = lab.run(
        &[
            "analyze",
            ".",
            "--provider",
            "codex",
            "--no-history",
            "--yes",
        ],
        false,
    )?;
    assert!(
        blocked["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("--allow-send"))
    );
    assert_eq!(
        lab.run(&["ai", "usage"], true)?["result"],
        serde_json::json!([])
    );
    assert_eq!(
        lab.run(&["ai", "history"], true)?["result"],
        serde_json::json!([])
    );
    assert!(!lab.repo.join("capsule.yaml").exists());
    Ok(())
}

#[test]
fn config_and_flags_refuse_invalid_budgets_and_ambiguous_permissions() -> Result<()> {
    let lab = Lab::new()?;
    assert_eq!(
        lab.run(&["ai", "config"], true)?["result"]["enabled"],
        false
    );
    for args in [
        &["ai", "setup"][..],
        &["ai", "setup", "--provider", "codex", "--max-requests", "0"],
        &["ai", "setup", "--provider", "codex", "--timeout", "0"],
        &["ai", "setup", "--provider", "codex", "--max-retries", "42"],
        &["ai", "setup", "--provider", "codex", "--context-limit", "1"],
        &["analyze", ".", "--allow-send"],
        &["analyze", ".", "--provider", "undefined"],
        &["analyze", ".", "--stream", "--no-stream"],
        &["run", ".", "--ai", "--dry-run", "--auto-fix"],
        &["run", ".", "--ai", "--auto-fix", "--max-attempts", "0"],
        &["run", ".", "--ai", "--auto-fix", "--patch-only"],
    ] {
        let v = lab.run(args, false)?;
        assert!(v["error"]["code"].is_string());
    }
    assert_eq!(
        lab.run(&["ai", "disable"], true)?["result"]["enabled"],
        false
    );
    assert_eq!(
        lab.run(&["ai", "history", "clear"], true)?["result"]["cleared"],
        0
    );
    Ok(())
}

#[test]
fn invalid_patch_id_cannot_be_exported() -> Result<()> {
    let lab = Lab::new()?;
    let v = lab.run(
        &[
            "patch",
            "export",
            "demo",
            "../escape",
            "--output-file",
            "result.patch",
        ],
        false,
    )?;
    assert_eq!(v["error"]["code"], "E_PATCH");
    assert!(!lab.repo.join("result.patch").exists());
    assert_eq!(
        lab.run(&["patches", "demo"], true)?["result"],
        serde_json::json!([])
    );
    Ok(())
}

#[test]
fn setup_never_persists_key_shaped_identifiers() -> Result<()> {
    let lab = Lab::new()?;
    // Exercise the key detector with a synthetic value built only at test time.
    let marker = format!("sk-{}", "x".repeat(40));
    let token = marker.as_str();
    let endpoint = format!("https://example.invalid/{token}");
    for args in [
        &["ai", "setup", "--provider", "codex", "--model", token][..],
        &[
            "ai",
            "setup",
            "--provider",
            "compatible",
            "--endpoint",
            &endpoint,
            "--model",
            "demo",
        ],
    ] {
        let v = lab.run(args, false)?;
        assert!(!v.to_string().contains(token));
        assert!(!lab.state.join("intelligence/settings.json").exists());
    }
    Ok(())
}
