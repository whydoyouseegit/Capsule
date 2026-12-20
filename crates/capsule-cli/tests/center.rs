use anyhow::Result;
use serde_json::Value;
use std::process::{Command, Stdio};

fn run(root: &std::path::Path, args: &[&str], ok: bool) -> Result<Value> {
    let out = Command::new(env!("CARGO_BIN_EXE_cap"))
        .env("CI", "1")
        .env("CAPSULE_HOME", root)
        .env("NO_COLOR", "1")
        .args(args)
        .arg("--json")
        .stdin(Stdio::null())
        .output()?;
    assert_eq!(out.status.success(), ok, "{args:?}");
    assert!(out.stderr.is_empty() && !out.stdout.contains(&27));
    Ok(serde_json::from_slice(&out.stdout)?)
}

#[test]
fn no_terminal_refuses_ui_before_launch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for args in [
        &["ui"][..],
        &["tui", "--no-animation", "--no-mouse"],
        &["ui", "test", "--screen", "logs"],
    ] {
        let v = run(dir.path(), args, false)?;
        assert_eq!(v["error"]["code"], "E_INPUT");
        assert!(
            v["error"]["message"]
                .as_str()
                .is_some_and(|s| s.contains("interactive terminal"))
        );
    }
    for flags in [
        &["--ui"][..],
        &["--ai", "--ui"],
        &["--ai", "--auto-fix", "--ui"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_capsule"))
            .env("CI", "1")
            .env("CAPSULE_HOME", dir.path())
            .args(["run", "owner/repo"])
            .args(flags)
            .stdin(Stdio::null())
            .output()?;
        assert_eq!(out.status.code(), Some(2));
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("interactive terminal")
                || String::from_utf8_lossy(&out.stdout).contains("interactive terminal")
        );
    }
    assert!(!dir.path().join("instances.sqlite3").exists());
    Ok(())
}
#[test]
fn theme_names_are_safe_and_settings_survive_reopening() -> Result<()> {
    let t = tempfile::tempdir()?;
    let dir = t.path();
    assert_eq!(
        run(dir, &["theme", "list"], true)?["result"]
            .as_array()
            .map(Vec::len),
        Some(9)
    );
    run(dir, &["theme", "set", "midnight"], true)?;
    assert_eq!(run(dir, &["theme", "current"], true)?["result"], "midnight");
    run(dir, &["theme", "set", "../secret"], false)?;
    run(dir, &["theme", "path"], true)?;
    let file = dir.join("themes/user.toml");
    std::fs::write(&file, "accent = '#ff00ee'")?;
    run(dir, &["theme", "set", "user"], true)?;
    std::fs::write(&file, "unknown = 'invalid'")?;
    assert_eq!(
        run(dir, &["theme", "current"], true)?["result"],
        "capsule-native"
    );
    Ok(())
}

#[test]
fn icons_persist_and_redirected_sessions_do_not_take_over_the_terminal() -> Result<()> {
    let t = tempfile::tempdir()?;
    for mode in ["unicode", "ascii", "none", "nerd", "auto"] {
        run(t.path(), &["config", "icons", mode], true)?;
        assert_eq!(
            run(t.path(), &["config", "icons"], true)?["result"]["mode"],
            mode
        );
    }
    run(t.path(), &["config", "icons", "unknown"], false)?;
    for args in [&[][..], &["--classic"]] {
        assert_eq!(
            run(t.path(), args, true)?["result"]["version"],
            env!("CARGO_PKG_VERSION")
        );
        let out = Command::new(env!("CARGO_BIN_EXE_capsule"))
            .args(args)
            .env("CAPSULE_HOME", t.path())
            .env_remove("CI")
            .stdin(Stdio::null())
            .output()?;
        assert!(out.status.success());
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("Capsule") && !text.contains("?1049h"));
    }
    Ok(())
}
