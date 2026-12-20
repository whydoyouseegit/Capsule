use anyhow::{Context, Result};
use capsule_core::{
    source::{self, Source},
    store,
};
use capsule_detect::{self as detect, env};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}
fn run(cwd: &Path, args: &[&str], ok: bool) -> Result<Value> {
    let home = tempfile::tempdir()?;
    let output = Command::new(env!("CARGO_BIN_EXE_capsule"))
        .args(args)
        .arg("--json")
        .env("CAPSULE_HOME", home.path())
        .env("CI", "1")
        .current_dir(cwd)
        .output()?;
    let text = String::from_utf8(output.stdout)?;
    assert!(!text.contains('\x1b'));
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.success(), ok, "{text}");
    let v: Value = serde_json::from_str(&text)?;
    assert_eq!(v["ok"], ok);
    Ok(v)
}
fn detect_fixture(name: &str) -> Result<Value> {
    let value = run(&fixture(name), &["run", ".", "--dry-run"], true)?;
    assert_eq!(value["stages"].as_array().context("stages")?.len(), 9);
    Ok(value["result"]["project"].clone())
}

#[test]
fn static_html() -> Result<()> {
    let p = detect_fixture("static")?;
    assert_eq!(p["language"], "Static");
    assert_eq!(p["internal_port"], 8000);
    assert_eq!(p["runnable"], true);
    Ok(())
}
#[test]
fn express_with_lock() -> Result<()> {
    let p = detect_fixture("express")?;
    assert_eq!(p["framework"], "Express");
    assert_eq!(p["install"], "npm ci");
    assert_eq!(p["version"], "22");
    Ok(())
}
#[test]
fn vite_with_pnpm() -> Result<()> {
    let p = detect_fixture("vite")?;
    assert_eq!(p["framework"], "Vite");
    assert_eq!(p["manager"], "pnpm");
    assert_eq!(p["manager_version"], "10.12.1");
    assert_eq!(p["internal_port"], 5173);
    Ok(())
}
#[test]
fn python_frameworks() -> Result<()> {
    let fast = detect_fixture("fastapi")?;
    assert_eq!(fast["framework"], "FastAPI");
    assert_eq!(
        fast["start"],
        "python -m uvicorn main:app --host 0.0.0.0 --port 8000"
    );
    let flask = detect_fixture("flask")?;
    assert_eq!(flask["framework"], "Flask");
    assert_eq!(flask["manager"], "pip");
    Ok(())
}
#[test]
fn docker_plans() -> Result<()> {
    let df = detect_fixture("dockerfile")?;
    assert_eq!(df["bases"][0], "python:3.12-alpine");
    assert_eq!(df["internal_port"], 8080);
    assert_eq!(df["environment"]["PORT"]["classification"], "Optional");
    let compose = detect_fixture("compose")?;
    assert_eq!(compose["service"], "web");
    assert_eq!(compose["internal_port"], 9090);
    assert_eq!(compose["external_port"], 8090);
    Ok(())
}
#[test]
fn missing_env_and_precedence() -> Result<()> {
    let raw = run(
        &fixture("missing"),
        &[
            "run",
            ".",
            "--port",
            "8181",
            "--memory",
            "2G",
            "--name",
            "chosen",
            "--dry-run",
        ],
        true,
    )?;
    let result = &raw["result"];
    assert_eq!(
        result["missing"],
        serde_json::json!(["DATABASE_URL", "OPENAI_API_KEY"])
    );
    assert_eq!(result["project"]["name"], "chosen");
    assert_eq!(
        result["project"]["environment"]["JWT_SECRET"]["classification"],
        "Generated"
    );
    assert_eq!(result["project"]["limits"]["cpu"], 0.5);
    assert_eq!(result["project"]["limits"]["memory"], 2147483648u64);
    assert_eq!(result["project"]["internal_port"], 4000);
    assert_eq!(result["project"]["external_port"], 8181);
    Ok(())
}
#[test]
fn unsupported_is_not_runnable() -> Result<()> {
    let p = detect_fixture("unsupported")?;
    assert_eq!(p["language"], "Rust");
    assert_eq!(p["runnable"], false);
    assert!(p["start"].is_null());
    Ok(())
}
#[test]
fn invalid_repositories_and_priority() -> Result<()> {
    for s in [
        "https://evil.example/owner/name",
        "../missing/root/path",
        "git@github.com:x/y",
        "-x/y",
        "owner/../etc",
        "user/name?foo",
        "https://github.com.evil/a/b",
        "https://github.com/u/r.git#ref",
    ] {
        assert!(source::parse(s).is_err(), "{s}");
    }
    for s in [
        "user/repo",
        "github.com/user/repo",
        "https://github.com/user/repo",
        "https://github.com/user/repo.git",
    ] {
        assert!(
            matches!(source::parse(s)?,Source::GitHub(ref s) if s=="https://github.com/user/repo.git")
        );
    }
    let root = tempfile::tempdir()?;
    fs::create_dir_all(root.path().join("user/repo"))?;
    fs::write(
        root.path().join("user/repo/index.html"),
        "<title>Local</title>",
    )?;
    let data = run(root.path(), &["inspect", "user/repo"], true)?;
    assert!(data["result"]["origin"]["repository_url"].is_null());
    assert_eq!(
        run(root.path(), &["inspect", "invalid"], false)?["error"]["code"],
        "E_SOURCE"
    );
    Ok(())
}
#[test]
fn secrets_and_dry_run() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path();
    fs::write(source.join("index.html"), "<title>Dry run</title>")?;
    fs::write(
        source.join("runtime.txt"),
        "SESSION_SECRET='private data'\n",
    )?;
    fs::write(source.join(".env"), "PRIVATE=hidden")?;
    fs::write(source.join("id_rsa"), "private key")?;
    fs::write(source.join("forbidden.pem"), "private key")?;
    fs::write(source.join(".env.example"), "SESSION_SECRET=")?;
    let out = run(
        source,
        &["run", ".", "--dry-run", "--env-file", "runtime.txt"],
        true,
    )?;
    assert!(!out.to_string().contains("private data"));
    assert_eq!(out["result"]["missing"], serde_json::json!([]));
    assert_eq!(fs::read_dir(source)?.count(), 6);
    let temp = tempfile::tempdir()?;
    let copy = temp.path().join("snapshot");
    source::copy_tree(
        &source.canonicalize()?,
        &copy,
        Some(&source.join("runtime.txt").canonicalize()?),
        true,
    )?;
    assert_eq!(fs::read_dir(copy)?.count(), 1);
    Ok(())
}
#[test]
fn monorepo_and_safe_init() -> Result<()> {
    let t = tempfile::tempdir()?;
    for app in ["front", "back"] {
        fs::create_dir(t.path().join(app))?;
        fs::write(t.path().join(app).join("index.html"), "<title>App</title>")?;
    }
    let error = run(t.path(), &["inspect", "."], false)?;
    assert!(error.to_string().contains("--path"));
    run(t.path(), &["inspect", ".", "--path", "../escape"], false)?;
    run(t.path(), &["init", "--path", "front"], true)?;
    let path = t.path().join("front/capsule.yaml");
    let first = fs::read_to_string(&path)?;
    run(t.path(), &["init", "--path", "front", "--yes"], false)?;
    assert_eq!(fs::read_to_string(&path)?, first);
    let plan = run(t.path(), &["inspect", ".", "--path", "front"], true)?;
    assert_eq!(plan["result"]["project"]["name"], "front");
    Ok(())
}
#[test]
fn secret_generation_and_env_extraction() -> Result<()> {
    let t = tempfile::tempdir()?;
    fs::write(
        t.path().join("sample.js"),
        r#"process.env.FOO; process.env["BAR"]; import.meta.env.VITE_TITLE;"#,
    )?;
    fs::write(
        t.path().join("sample.py"),
        r#"os.getenv("DEBUG"); os.environ["PASSWORD"]"#,
    )?;
    let vars = env::discover(
        t.path(),
        &detect::files(t.path())?,
        &Default::default(),
        Default::default(),
    )?;
    for name in ["FOO", "BAR", "VITE_TITLE", "DEBUG", "PASSWORD"] {
        assert!(vars.contains_key(name), "{name}");
    }
    assert!(vars["PASSWORD"].secret && vars["PASSWORD"].required);
    let first = store::generate();
    assert_eq!(first.len(), 64);
    assert_ne!(first, store::generate());
    assert!(env::dotenv("KEY=a\nKEY=b").is_err());
    Ok(())
}
#[test]
fn dockerfile_and_compose_rejections() -> Result<()> {
    let t = tempfile::tempdir()?;
    let path = t.path().join("compose.yaml");
    for extra in [
        "privileged: true",
        "volumes: ['/var/run/docker.sock:/var/run/docker.sock']",
        "network_mode: host",
        "pid: host",
        "ipc: host",
        "devices: ['/dev/null']",
        "cap_add: [SYS_ADMIN]",
        "build: ../",
        "env_file: /etc/passwd",
        "extends: other",
        "ports: ['0.0.0.0:8000:80']",
        "environment: {TOKEN: abc}",
    ] {
        fs::write(
            &path,
            format!("services:\n  web:\n    image: alpine\n    {extra}\n"),
        )?;
        let e = run(t.path(), &["run", ".", "--dry-run", "-y"], false)?;
        assert_eq!(e["error"]["code"], "E_POLICY", "{extra}");
    }
    fs::remove_file(path)?;
    for line in [
        "RUN --network=host true",
        "RUN --mount=type=ssh true",
        "VOLUME /data",
        "ADD https://example.com /",
        "RUN --security=insecure whoami",
        "ENV API_KEY=hidden",
        "ONBUILD RUN true",
        "# syntax=attacker/frontend",
        "RUN --net\\\nwork=host true",
    ] {
        fs::write(
            t.path().join("Dockerfile"),
            format!("FROM alpine\n{line}\nEXPOSE 80"),
        )?;
        assert_eq!(
            run(t.path(), &["inspect", "."], false)?["error"]["code"],
            "E_POLICY",
            "{line}"
        );
    }
    Ok(())
}
#[test]
fn generated_dockerfiles() -> Result<()> {
    for name in ["vite", "express", "fastapi", "static", "flask"] {
        let dir = fixture(name);
        let files = detect::files(&dir)?;
        let p = detect::detect(&dir, name, &files, &Default::default())?;
        let dockerfile = detect::docker::generate(&p, &dir)?;
        assert!(dockerfile.contains("USER 1000:1000"));
        assert!(dockerfile.contains("CMD ["));
        assert!(!dockerfile.contains("SECRET"));
        if name == "express" {
            assert!(
                dockerfile.find("npm").context("install")?
                    < dockerfile.find("COPY --chown").context("source")?
            );
        }
    }
    Ok(())
}
#[test]
fn port_conflict() -> Result<()> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    assert!(capsule_runtime::check_port(listener.local_addr()?.port()).is_err());
    Ok(())
}

#[test]
fn next_yarn_and_runtime_pin() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"private":true,"scripts":{"build":"next build","start":"next start"},"dependencies":{"next":"15.3.8"},"packageManager":"yarn@1.22.22"}"#,
    )?;
    fs::write(dir.path().join(".nvmrc"), "v20.19.0\n")?;
    let result = run(dir.path(), &["inspect", "."], true)?;
    let project = &result["result"]["project"];
    assert_eq!(project["version"], "20.19.0");
    assert_eq!(project["framework"], "Next.js");
    assert_eq!(project["manager"], "yarn");
    assert_eq!(project["build"], "yarn run build");
    assert_eq!(project["start"], "yarn run start");
    Ok(())
}

#[test]
fn detection_only_languages() -> Result<()> {
    for (marker, language) in [
        ("Cargo.toml", "Rust"),
        ("go.mod", "Go"),
        ("pom.xml", "Java"),
        ("composer.json", "PHP"),
        ("app.csproj", ".NET"),
        ("Gemfile", "Ruby"),
    ] {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join(marker), "")?;
        let p = detect::detect(
            dir.path(),
            "project",
            &detect::files(dir.path())?,
            &Default::default(),
        )?;
        assert_eq!(p.language, language);
        assert!(!p.runnable);
    }
    Ok(())
}

#[test]
fn env_metadata_is_value_free() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = store::Store::at(dir.path().to_owned())?;
    let p = detect::detect(
        &fixture("static"),
        "static",
        &["index.html".to_owned()],
        &Default::default(),
    )?;
    let d = capsule_runtime::Deployment::new(store::generate(), store::generate(), &p)?;
    let marker = store::generate();
    let mut env = env::Variables::new();
    env.insert(
        "SESSION_SECRET".into(),
        env::Variable {
            secret: true,
            default: Some(marker.clone()),
            ..Default::default()
        },
    );
    let i = store::Instance {
        launch: None,
        name: p.name.clone(),
        runtime: p.runtime(),
        framework: None,
        config: None,
        status: store::Status::Created,
        origin: source::Origin {
            source: ".".into(),
            repository_url: None,
            commit: None,
            path: ".".into(),
        },
        created_at: store::now(),
        started_at: None,
        url: d.url(),
        deployment: d,
        environment: env,
        keys: vec!["SESSION_SECRET".into()],
        persisted: false,
    };
    db.save(&i)?;
    assert!(db.available("STATIC").is_err());
    let saved = db.get(&p.name)?;
    assert!(saved.environment["SESSION_SECRET"].default.is_none());
    assert!(
        !String::from_utf8_lossy(&fs::read(dir.path().join("instances.sqlite3"))?)
            .contains(&marker)
    );
    db.forget(&saved)?;
    assert!(db.all()?.is_empty());
    Ok(())
}

#[test]
fn invalid_options_return_json_before_io() -> Result<()> {
    for flags in [
        ["--detach", "--ephemeral"],
        ["--port", "65536"],
        ["--cpu", "NaN"],
    ] {
        let json = run(&fixture("static"), &["run", ".", flags[0], flags[1]], false)?;
        assert_eq!(json["error"]["code"], "E_INPUT");
    }
    Ok(())
}

#[test]
fn explicit_host_port_and_runtime_port_are_independent() -> Result<()> {
    let t = tempfile::tempdir()?;
    fs::write(
        t.path().join("package.json"),
        r#"{"scripts":{"start":"node index.js"}}"#,
    )?;
    fs::write(t.path().join(".env"), "PORT=8500\n")?;
    let args = [
        "run",
        ".",
        "--dry-run",
        "--port",
        "8010",
        "--env-file",
        ".env",
    ];
    let result = run(t.path(), &args, true)?;
    let project = &result["result"]["project"];
    assert_eq!(project["internal_port"], 8500);
    assert_eq!(project["external_port"], 8010);
    fs::write(
        t.path().join("capsule.yaml"),
        "version: 1\nstart: {port: 8000}\n",
    )?;
    let result = run(t.path(), &args, false)?;
    assert!(
        result["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("conflicts"))
    );
    Ok(())
}
