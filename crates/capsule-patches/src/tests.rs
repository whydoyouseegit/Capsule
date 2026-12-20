use super::*;
use anyhow::Result;
use capsule_context::Redactor;
use std::{fs, process::Command};

fn action(kind: &str, target: &str, value: &str) -> Change {
    Change {
        kind: kind.into(),
        target: target.into(),
        value: value.into(),
        original: String::new(),
    }
}

fn proposal(changes: Vec<Change>) -> Proposal {
    Proposal {
        category: "runtime_mismatch".into(),
        summary: "Review the deployment settings".into(),
        evidence: vec!["package.json".into()],
        changes,
        requires_confirmation: true,
    }
}

fn project(files: &[(&str, &str)]) -> Result<(tempfile::TempDir, Engine)> {
    let t = tempfile::tempdir()?;
    let root = t.path().join("repo");
    fs::create_dir(&root)?;
    for (name, content) in files {
        fs::write(root.join(name), content)?;
    }
    let engine = Engine::new(&t.path().join("private"), "demo")?;
    Ok((t, engine))
}

const PKG: &str = r#"{"name":"demo","engines":{"node":">=22"},"scripts":{"start":"node server.js","build":"tsc","preview":"vite preview","cleanup":"node util.js","bad":"rm -r ./"}}"#;

#[test]
fn rejects_malformed_and_unsafe_output() -> Result<()> {
    let p = proposal(vec![action("update_port", "port", "8080")]);
    let raw = serde_json::to_string(&p)?;
    assert_eq!(parse(&raw)?, p);
    for bad in [
        "{}".to_owned(),
        format!("{raw} ..."),
        format!("\u{1b}[0m{raw}"),
        raw.replace("true", "false"),
        raw.replace("8080", "65536"),
        raw.replace("update_port", "arbitrary_execution"),
        raw.replace("\"port\"", "\"../root\""),
        raw.replace("\"original\":", "\"extra\":1,\"original\":"),
        raw.replace("\"category\":", "\"category\":\"fake\",\"category\":"),
    ] {
        assert!(parse(&bad).is_err());
    }
    for cmd in [
        "sh -c whoami",
        "node ../a.js",
        "npm run start --unsafe",
        "npm start && rm",
        "python -c xxx",
        "npx db migrate",
    ] {
        let proposal = proposal(vec![action("update_start_command", "start", cmd)]);
        assert!(parse(&serde_json::to_string(&proposal)?).is_err());
    }
    let wire = schema();
    assert_eq!(wire["additionalProperties"], false);
    assert_eq!(
        wire["properties"]["changes"]["items"]["additionalProperties"],
        false
    );
    Ok(())
}

#[test]
fn hostile_paths_and_sources_cannot_write_or_escape() -> Result<()> {
    let (t, e) = project(&[("index.html", "a"), (".env", "JWT_SECRET=never-save-this")])?;
    let root = t.path().join("repo");
    for name in [
        "../secret.js",
        "/etc/passwd",
        "C:\\escape.js",
        "server.js:stream",
        ".git/config",
        "NUL.ts",
        "data/tmp.js",
        ".env",
        ".github/workflows/test.js",
        "Dockerfile",
        "a//b.js",
        "capsule.yaml",
    ] {
        let change = Change {
            original: "a".into(),
            ..action("text_patch", name, "xx")
        };
        let proposal = proposal(vec![change]);
        assert!(parse(&serde_json::to_string(&proposal)?).is_err(), "{name}");
    }
    assert!(e.get("../escape").is_err());
    let partial = proposal(vec![
        action("update_port", "port", "8080"),
        action("configure_managed_service", "mysql", "91"),
    ]);
    assert!(
        e.propose(&root, "deployment", &partial, &Redactor::new(&[]))
            .is_err()
    );
    assert!(e.list()?.is_empty());
    assert!(!root.join("capsule.yaml").exists());
    Ok(())
}

#[test]
fn private_apply_replay_verify_and_revert() -> Result<()> {
    let (t, e) = project(&[
        ("package.json", PKG),
        (".env", "SESSION_SECRET=not-in-history"),
    ])?;
    let root = t.path().join("repo");
    let p = proposal(vec![
        action("update_runtime", "node", "22"),
        action("update_start_command", "start", "npm run preview"),
        action("update_port", "port", "8080"),
    ]);
    let patch = e.propose(&root, "deployment", &p, &Redactor::new(&[]))?;
    assert!(patch.automatic);
    assert_eq!(patch.files, ["capsule.yaml"]);
    assert!(!serde_json::to_string(&e.list()?)?.contains("not-in-history"));
    assert!(patch.diff.contains("--- /dev/null"));
    let workspace = e.apply(&patch.id, &root)?;
    assert_eq!(e.workspace(&patch.id)?, workspace);
    assert_ne!(workspace, root);
    assert!(!workspace.join(".env").exists());
    assert!(!root.join("capsule.yaml").exists());
    let cfg = capsule_detect::config::Config::parse(&fs::read_to_string(
        workspace.join("capsule.yaml"),
    )?)?;
    assert_eq!(cfg.start.port, Some(8080));
    assert_eq!(cfg.runtime.version.as_deref(), Some("22"));
    assert_eq!(e.get(&patch.id)?.verification, "unverified");
    e.verify(&patch.id, false)?;
    assert!(e.apply(&patch.id, &root).is_err());
    e.revert(&patch.id)?;
    assert!(!workspace.exists());
    let reopened = Engine::new(&t.path().join("private"), "Demo")?;
    assert_eq!(reopened.get(&patch.id)?.status, "reverted");
    assert_eq!(reopened.get(&patch.id)?.verification, "failed");
    reopened.apply(&patch.id, &root)?;
    assert_eq!(reopened.get(&patch.id)?.verification, "unverified");
    assert_eq!(fs::read_to_string(root.join("package.json"))?, PKG);
    Ok(())
}

#[test]
fn refuse_changed_source_or_private_edits() -> Result<()> {
    let (t, e) = project(&[("index.html", "<html>")])?;
    let root = t.path().join("repo");
    let p = proposal(vec![action("update_capsule_config", "start.port", "8090")]);
    let patch = e.propose(&root, "deployment", &p, &Redactor::new(&[]))?;
    fs::write(root.join("index.html"), "new")?;
    assert!(e.apply(&patch.id, &root).is_err());
    assert_eq!(e.get(&patch.id)?.status, "proposed");
    fs::write(root.join("index.html"), "<html>")?;
    let dest = e.apply(&patch.id, &root)?;
    fs::write(dest.join("changes.txt"), "manually edited")?;
    assert!(e.verify(&patch.id, true).is_err());
    assert!(e.revert(&patch.id).is_err());
    assert!(dest.join("changes.txt").exists());
    Ok(())
}

#[test]
fn credentials_cannot_enter_review_history() -> Result<()> {
    let (t, e) = project(&[
        ("index.html", "untouched"),
        (
            "app.js",
            "const DATABASE_URL = \"postgres://sensitive:pass@db.local/data\"",
        ),
    ])?;
    let root = t.path().join("repo");
    let redactor = Redactor::new(&["a-known-value".into()]);
    let mut secret = proposal(vec![action("update_port", "port", "8765")]);
    secret.summary = "Inspect a-known-value".into();
    assert!(e.propose(&root, "deployment", &secret, &redactor).is_err());
    let change = Change {
        original: "const".into(),
        ..action("text_patch", "app.js", "let")
    };
    assert!(
        e.propose(&root, "deployment", &proposal(vec![change]), &redactor)
            .is_err()
    );
    assert!(e.list()?.is_empty());
    Ok(())
}

#[test]
fn manual_operations_cannot_be_promoted_to_automatic() -> Result<()> {
    let (t, e) = project(&[("package.json", PKG), ("server.js", "listen(3000);")])?;
    let root = t.path().join("repo");
    for change in [
        action("update_runtime", "node", "20"),
        action("add_dependency", "pg", "8.15.0"),
        action("configure_managed_service", "postgres", "17"),
        action("suggest_environment_variable", "JWT_SECRET", "required"),
        action("update_capsule_config", "runtime.packageManager", "pnpm"),
        action("update_start_command", "start", "npm run cleanup"),
        action("update_start_command", "start", "node server.js"),
        Change {
            original: "3000".into(),
            ..action("text_patch", "server.js", "9090")
        },
    ] {
        let p = e.propose(
            &root,
            "deployment",
            &proposal(vec![change]),
            &Redactor::new(&[]),
        )?;
        assert!(!p.automatic);
    }
    let script = proposal(vec![action(
        "update_build_command",
        "build",
        "npm run build",
    )]);
    assert!(
        e.propose(&root, "deployment", &script, &Redactor::new(&[]))?
            .automatic
    );
    let unknown = proposal(vec![action(
        "update_start_command",
        "start",
        "npm run missing",
    )]);
    assert!(
        e.propose(&root, "deployment", &unknown, &Redactor::new(&[]))
            .is_err()
    );
    Ok(())
}

#[test]
fn workdir_must_exist_and_remain_in_project() -> Result<()> {
    let (t, e) = project(&[("index.html", "<html>")])?;
    let root = t.path().join("repo");
    let workdir = proposal(vec![action(
        "update_generated_dockerfile",
        "workdir",
        "web",
    )]);
    assert!(
        e.propose(&root, "deployment", &workdir, &Redactor::new(&[]))
            .is_err()
    );
    fs::create_dir(root.join("web"))?;
    let patch = e.propose(&root, "deployment", &workdir, &Redactor::new(&[]))?;
    assert!(patch.diff.contains("+WORKDIR /app/web"));
    assert!(!root.join("Dockerfile").exists());
    Ok(())
}

#[test]
fn dependency_and_literal_hunks_apply_with_git() -> Result<()> {
    let (t, e) = project(&[
        ("requirements.txt", "flask==3.1.0\r\n"),
        ("app.py", "print('before')"),
    ])?;
    let root = t.path().join("repo");
    let p = proposal(vec![
        action("update_dependency", "flask", "3.1.1"),
        action("add_dependency", "psycopg", "3.2.0"),
        action("update_port", "port", "8765"),
        Change {
            original: "'before'".into(),
            ..action("text_patch", "app.py", "'after'")
        },
    ]);
    let patch = e.propose(&root, "deployment", &p, &Redactor::new(&[]))?;
    assert!(patch.diff.contains("\\ No newline at end of file"));
    assert_eq!(patch.files.len(), 3);
    let file = t.path().join("test.patch");
    fs::write(&file, patch.diff)?;
    if let Ok(status) = Command::new("git")
        .current_dir(&root)
        .args(["apply", "--check"])
        .arg(&file)
        .status()
    {
        assert!(status.success());
    }
    let private = e.apply(&patch.id, &root)?;
    assert!(fs::read_to_string(private.join("requirements.txt"))?.contains("flask==3.1.1"));
    assert_eq!(fs::read_to_string(root.join("app.py"))?, "print('before')");
    Ok(())
}

#[cfg(unix)]
#[test]
fn linked_input_is_rejected() -> Result<()> {
    let (t, e) = project(&[("index.html", "untouched")])?;
    let root = t.path().join("repo");
    std::os::unix::fs::symlink(t.path(), root.join("external"))?;
    assert!(
        e.propose(
            &root,
            "deployment",
            &proposal(vec![action("update_port", "port", "8080")]),
            &Redactor::new(&[])
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn ordinary_script_names_do_not_authorize_unreviewed_bodies() -> Result<()> {
    let (t, e) = project(&[("server.js", "listen(3000)")])?;
    let root = t.path().join("repo");
    let p = proposal(vec![action("update_start_command", "start", "npm start")]);
    for (body, auto) in [
        ("node server.js", true),
        ("node --eval=work", false),
        ("node scripts/migrate.js", false),
        ("vite --config alternate.js", false),
        ("node src/missing.js", false),
        ("next start && npm run release", false),
    ] {
        let package = serde_json::json!({"scripts":{"start":body}});
        fs::write(root.join("package.json"), package.to_string())?;
        assert_eq!(
            e.propose(&root, "attempt", &p, &Redactor::new(&[]))?
                .automatic,
            auto
        );
    }
    Ok(())
}

#[test]
fn runtime_and_workdir_changes_cannot_implicitly_switch_applications() -> Result<()> {
    let (t, e) = project(&[("package.json", PKG), ("requirements.txt", "Flask==3.1.1")])?;
    let root = t.path().join("repo");
    let p = proposal(vec![action("update_runtime", "python", "3.12")]);
    assert!(
        !e.propose(&root, "attempt", &p, &Redactor::new(&[]))?
            .automatic
    );
    let dir = proposal(vec![action("update_generated_dockerfile", "workdir", ".")]);
    for spec in [
        "FROM node:22\nWORKDIR /other\nCOPY . .\nEXPOSE 3000",
        "FROM node:5000/example/custom\nWORKDIR /app\nCOPY . .\nWORKDIR /other\nEXPOSE 3000",
        "FROM custom:1\nWORKDIR /app\nCOPY . .\nWORKDIR /other\nEXPOSE 3000",
    ] {
        fs::write(root.join("Dockerfile"), spec)?;
        assert!(
            !e.propose(&root, "attempt", &dir, &Redactor::new(&[]))?
                .automatic
        );
    }
    Ok(())
}

#[test]
fn deployment_ownership_and_verification_follow_the_final_tree() -> Result<()> {
    let (t, e) = project(&[("index.html", "<html>")])?;
    let root = t.path().join("repo");
    let p = proposal(vec![action("update_port", "port", "8041")]);
    let first = e.propose(&root, "attempt", &p, &Redactor::new(&[]))?;
    let dir = e.apply(&first.id, &root)?;
    let second = e.propose(
        &dir,
        "attempt",
        &proposal(vec![action("update_port", "port", "8042")]),
        &Redactor::new(&[]),
    )?;
    e.apply(&second.id, &dir)?;
    assert!(e.deployed(&first.id, "other", "live", true).is_err());
    e.deployed(&first.id, "attempt", "live", false)?;
    e.deployed(&second.id, "attempt", "live", true)?;
    assert_eq!(e.get(&first.id)?.verification, "superseded");
    assert_eq!(e.get(&second.id)?.verification, "passed");
    assert!(e.list()?.iter().all(|p| p.instance_id == "live"));
    Ok(())
}
