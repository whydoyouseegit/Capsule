use anyhow::{Context, Result};
use capsule_services::{Kind, Service, migrations::Migration};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}
fn call(home: &Path, cwd: &Path, args: &[&str], ok: bool) -> Result<Value> {
    let out = Command::new(env!("CARGO_BIN_EXE_cap"))
        .env("CI", "1")
        .env("CAPSULE_HOME", home)
        .current_dir(cwd)
        .args(args)
        .arg("--json")
        .output()?;
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(v["ok"], ok, "{v}");
    assert_eq!(out.status.success(), ok);
    Ok(v)
}
#[test]
fn providers_map_only_unique_runtime_passwords() -> Result<()> {
    for kind in capsule_services::ALL {
        let s = Service::parse(kind.name(), "demo-web")?;
        assert!(!s.image().contains("latest"));
        let app = capsule_core::store::generate();
        let admin = capsule_core::store::generate();
        assert_ne!(app, admin);
        let fields = s.fields(&app);
        assert!(fields["url"].contains(&app));
        assert!(!fields["url"].contains(&admin));
        assert_ne!(fields["user"], "root");
        assert!(kind.provider().probe.len() > 8);
        assert!(!serde_json::to_string(&s)?.contains(&app));
    }
    for bad in [
        "postgres:latest",
        "redis:7;echo",
        "mysql:8.4-alpine",
        "postgres:18",
        "https://example.com",
    ] {
        assert!(Service::parse(bad, "app").is_err());
    }
    Ok(())
}
#[test]
fn app_matrix() -> Result<()> {
    let home = tempfile::tempdir()?;
    for (fixture, service, framework) in [
        ("nextjs-postgres", "postgres", "Next.js"),
        ("express-postgres", "postgres", "Express"),
        ("fastapi-postgres", "postgres", "FastAPI"),
        ("flask-mysql", "mysql", "Flask"),
        ("express-redis", "redis", "Express"),
        ("nextjs-postgres-redis", "postgres", "Next.js"),
    ] {
        let result = call(
            home.path(),
            &fixtures().join(fixture),
            &["run", ".", "--dry-run", "--auto-services"],
            true,
        )?;
        let p = &result["result"]["project"];
        assert_eq!(p["framework"], framework);
        assert_eq!(p["managed"][0]["kind"], service);
        if fixture == "nextjs-postgres-redis" {
            assert_eq!(p["managed"][1]["kind"], "redis");
        }
        if fixture == "express-postgres" {
            for key in ["DATABASE_DIRECT_URL", "DATABASE_URL"] {
                let v = &p["environment"][key];
                assert_eq!(v["secret"], true);
                assert_eq!(v["required"], true);
                assert_eq!(v["state"], "Managed");
                assert_eq!(v["scope"], "Runtime");
            }
        }
    }
    let c = call(
        home.path(),
        &fixtures().join("compose-services"),
        &["run", ".", "--dry-run", "--db", "postgres", "--redis"],
        true,
    )?;
    assert_eq!(
        c["result"]["project"]["managed"]
            .as_array()
            .context("services")?
            .len(),
        2
    );
    let p = call(
        home.path(),
        &fixtures().join("prisma"),
        &["run", ".", "--dry-run", "--auto-services", "--migrate"],
        true,
    )?;
    assert_eq!(p["result"]["project"]["migration"]["tool"], "Prisma");
    call(
        home.path(),
        &fixtures().join("invalid-service"),
        &["inspect", "."],
        false,
    )?;
    let all = call(
        home.path(),
        &fixtures().join("monorepo"),
        &["run", ".", "--all", "--dry-run"],
        true,
    )?;
    assert_eq!(all["result"].as_array().context("apps")?.len(), 2);
    Ok(())
}
#[test]
fn cache_tracks_uncommitted_files_and_rejects_corruption() -> Result<()> {
    let home = tempfile::tempdir()?;
    let app = tempfile::tempdir()?;
    fs::write(app.path().join("index.html"), "<title>sample</title>")?;
    fs::write(app.path().join(".env"), "PRIVATE_KEY=sentinel-secret")?;
    let run = |extra: &str| call(home.path(), app.path(), &["inspect", ".", extra], true);
    assert_eq!(run("--offline")?["result"]["analysis_cached"], false);
    assert_eq!(run("--offline")?["result"]["analysis_cached"], true);
    assert_eq!(run("--fresh")?["result"]["analysis_cached"], false);
    let cache = home.path().join("cache-v2");
    for item in fs::read_dir(cache)? {
        let path = item?.path();
        if path
            .file_name()
            .is_some_and(|s| s.to_string_lossy().starts_with("plan-"))
        {
            assert!(!fs::read_to_string(&path)?.contains("sentinel-secret"));
            fs::write(path, "damaged")?;
        }
    }
    assert_eq!(run("--offline")?["result"]["analysis_cached"], false);
    fs::write(
        app.path().join("capsule.yaml"),
        "version: 2\nstart: {port: 9000}",
    )?;
    let updated = run("--offline")?;
    assert_eq!(updated["result"]["analysis_cached"], false);
    assert_eq!(updated["result"]["project"]["internal_port"], 9000);
    for sub in ["size", "list", "info", "prune", "clean"] {
        call(home.path(), app.path(), &["cache", sub], true)?;
    }
    assert_eq!(
        call(home.path(), app.path(), &["cache"], true)?["result"]["bytes"],
        0
    );
    let err = call(
        home.path(),
        app.path(),
        &["inspect", "owner/repo", "--offline"],
        false,
    )?;
    assert!(
        err["error"]["message"]
            .as_str()
            .is_some_and(|s| s.contains("Offline"))
    );
    Ok(())
}
#[test]
fn unknown_database_and_ignored_evidence() -> Result<()> {
    let app = tempfile::tempdir()?;
    let dir = app.path();
    let home = tempfile::tempdir()?;
    fs::write(
        dir.join("package.json"),
        r#"{"scripts":{"start":"node server.js"},"devDependencies":{"pg":"8"}}"#,
    )?;
    fs::write(dir.join("README.md"), "PostgreSQL and redis")?;
    fs::write(dir.join(".env.example"), "DATABASE_URL=\nOPENAI_API_KEY=")?;
    fs::create_dir(dir.join("tests"))?;
    fs::write(
        dir.join("tests/db.js"),
        "import redis from 'redis'; process.env.TEST_SECRET",
    )?;
    let res = call(
        home.path(),
        dir,
        &["run", ".", "--dry-run", "--auto-services"],
        true,
    )?;
    let p = &res["result"]["project"];
    assert_eq!(p["managed"], serde_json::json!([]));
    assert_eq!(p["infrastructure"][0]["confidence"], "Unknown");
    assert_eq!(p["infrastructure"][1]["confidence"], "Low");
    assert_eq!(p["environment"]["TEST_SECRET"]["scope"], "Test");
    assert_eq!(p["environment"]["TEST_SECRET"]["required"], false);
    assert_eq!(p["environment"]["OPENAI_API_KEY"]["generate"], false);
    Ok(())
}
#[test]
fn policy_guards_migrations_and_unsafe_configs() {
    for cmd in [
        "prisma migrate reset",
        "prisma db push",
        "npx prisma migrate deploy",
        "mysql drop",
        "sh -c whoami",
        "node migrate.js --force",
    ] {
        assert!(Migration::new("Custom", cmd).is_err());
    }
    for bad in [
        "version: 1\nservices: {redis: {}}",
        "version: 2\nservices: {redis: {database: unsafe}}",
        "version: 2\nservices: {mysql: {version: latest}}",
        "version: 2\nenvironment: {DATABASE_URL: {from: services.postgres.url}}",
        "version: 2\nservices: {postgres: {database: 'x;DROP'}}",
        "version: 2\nhealthcheck: {path: '//example.com'}",
        "version: 2\nmigrations: {command: 'prisma db push'}",
        "version: 2\nservices: {postgres: {}}\nenvironment: {X: {from: services.postgres.url, default: 'bad'}}",
    ] {
        assert!(capsule_detect::config::Config::parse(bad).is_err(), "{bad}");
    }
}
#[test]
fn service_switches_and_commands() -> Result<()> {
    let home = tempfile::tempdir()?;
    let app = fixtures().join("static");
    for args in [
        "--db postgres --no-services",
        "--migrate --no-migrations",
        "--db-version 17",
        "--offline --no-cache",
        "--fresh --offline",
        "--db postgres --service postgres",
        "--service redis:latest",
        "--no-services --auto-services",
        "--redis-version 7",
    ] {
        let mut params = vec!["run", ".", "--dry-run"];
        params.extend(args.split_whitespace());
        call(home.path(), &app, &params, false)?;
    }
    let value = call(
        home.path(),
        &app,
        &[
            "run",
            ".",
            "--dry-run",
            "--service",
            "postgres:17",
            "--service",
            "redis:7",
        ],
        true,
    )?;
    assert_eq!(
        value["result"]["project"]["managed"][0]["kind"],
        serde_json::to_value(Kind::Postgres)?
    );
    for shell in ["powershell", "fish", "zsh", "bash"] {
        let v = call(home.path(), &app, &["completions", shell], true)?;
        assert!(v["result"].as_str().is_some_and(|v| v.contains("cap")));
    }
    call(home.path(), &app, &["explain", "E_POLICY"], true)?;
    call(home.path(), &app, &["services"], true)?;
    Ok(())
}
#[test]
fn old_database_migrates_in_place_and_serializes_writers() -> Result<()> {
    use capsule_core::store::Store;
    let temp = tempfile::tempdir()?;
    let store = Store::at(temp.path().into())?;
    let other = Store::at(temp.path().into())?;
    let guard = store.lock("preview")?;
    assert!(other.lock("Preview").is_err());
    drop(guard);
    other.lock("preview")?;
    let v = serde_json::json!({"id":"1","operation":"a","container_id":"old","relay_id":"relay","network_id":"net","image_id":"image","image_owned":true,"internal_port":80,"external_port":8080,"limits":{"cpu":1.0,"memory":1073741824,"pids":256}});
    let d: capsule_runtime::Deployment = serde_json::from_value(v)?;
    assert_eq!(d.container_id, "old");
    assert!(d.services.is_empty());
    assert!(d.migration.is_none());
    Ok(())
}

#[test]
fn language_specific_runtime_dependencies_have_evidence() -> Result<()> {
    use capsule_services::detect::{Confidence, Scanner};
    for (file, contents, kind) in [
        (
            "pyproject.toml",
            "[project]\ndependencies = ['asyncpg>=0.29']",
            Kind::Postgres,
        ),
        (
            "Cargo.toml",
            "[dependencies]\ntokio-postgres = '0.7'",
            Kind::Postgres,
        ),
        (
            "go.mod",
            "require github.com/redis/go-redis/v9 v9.0.0",
            Kind::Redis,
        ),
        ("Gemfile", "gem 'mysql2'", Kind::Mysql),
        (
            "composer.json",
            r#"{"require":{"ext-mongodb":"*"}}"#,
            Kind::Mongodb,
        ),
        (
            "prisma/schema.prisma",
            "provider = \"postgresql\"",
            Kind::Postgres,
        ),
        (
            "settings.py",
            "'ENGINE': 'django.db.backends.mysql'",
            Kind::Mysql,
        ),
        (
            "drizzle.config.ts",
            "export default defineConfig({dialect:'postgresql'})",
            Kind::Postgres,
        ),
        (
            "data-source.ts",
            "const options = {type:'mariadb'}",
            Kind::Mariadb,
        ),
        ("sequelize.config.js", "dialect: 'mysql'", Kind::Mysql),
        ("app.py", "from valkey import Valkey", Kind::Valkey),
    ] {
        let mut scanner = Scanner::default();
        scanner.scan(&[file.into()], |_| Ok(Some(contents.into())))?;
        let findings = scanner.finish(std::iter::empty());
        assert!(
            findings.iter().any(|f| f.kind == Some(kind)
                && f.confidence >= Confidence::High
                && f.evidence.iter().any(|e| e.contains(file))),
            "{file}: {findings:?}"
        );
    }
    Ok(())
}

#[test]
fn real_migration_layouts_have_forward_commands() -> Result<()> {
    use capsule_services::migrations::detect;
    for (tool, package, files) in [
        ("Drizzle", "drizzle-kit", vec!["drizzle.config.ts"]),
        ("Knex", "knex", vec!["knexfile.js"]),
        ("Sequelize", "sequelize-cli", vec!["config/config.json"]),
        ("TypeORM", "typeorm", vec!["data-source.js"]),
        ("Django", "", vec!["manage.py", "api/migrations/0001.py"]),
        ("Alembic", "", vec!["alembic.ini"]),
        (
            "SQLx",
            "",
            vec!["Cargo.toml", "migrations/20260101_init.sql"],
        ),
    ] {
        let p = serde_json::json!({"devDependencies":{(package):"1"}}).to_string();
        let m = detect(
            &files.into_iter().map(String::from).collect::<Vec<_>>(),
            &p,
            "[dependencies]\nsqlx = '0.8'",
        )?
        .context("Migration missing")?;
        assert_eq!(m.tool, tool);
    }
    Ok(())
}

#[test]
fn project_config_validation_and_legacy_rules() -> Result<()> {
    use capsule_detect::config::Config;
    let raw = fs::read_to_string(fixtures().join("../../examples/nextjs-postgres/capsule.yaml"))?;
    let cfg = Config::parse(&raw)?;
    assert_eq!(cfg.version, 2);
    assert!(Config::parse("version: 2\nservices:\n  redis:\n    version: 7").is_err());
    assert!(Config::parse("version: 2\nservices:\n  redis:\n    persistent: 'false'").is_err());
    assert!(Config::parse("version: 1\nstart: {port: 8000}").is_ok());
    assert!(!capsule_security::can_generate("TELEGRAM_BOT_TOKEN"));
    Ok(())
}
