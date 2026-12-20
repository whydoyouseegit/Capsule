pub mod config;
pub mod docker;
pub mod env;
pub mod languages;

use anyhow::{Context, Result, bail, ensure};
use capsule_security as policy;
use config::Config;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

pub const COMPOSE: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yml",
    "docker-compose.yaml",
];
const MARKERS: [&str; 14] = [
    "package.json",
    "Dockerfile",
    "index.html",
    "requirements.txt",
    "pyproject.toml",
    "Pipfile",
    "poetry.lock",
    "Cargo.toml",
    "go.mod",
    "pom.xml",
    "composer.json",
    "Gemfile",
    "capsule.yaml",
    "build.gradle",
];

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub name: String,
    pub language: String,
    pub framework: Option<String>,
    pub version: Option<String>,
    pub manager: Option<String>,
    pub manager_version: Option<String>,
    pub install: Option<String>,
    pub build: Option<String>,
    pub start: Option<String>,
    pub internal_port: Option<u16>,
    pub external_port: Option<u16>,
    pub environment: env::Variables,
    pub services: BTreeSet<String>,
    pub infrastructure: Vec<capsule_services::detect::Finding>,
    pub configured: Vec<capsule_services::Service>,
    pub managed: Vec<capsule_services::Service>,
    pub sql_driver: Option<String>,
    pub migration: Option<capsule_services::migrations::Migration>,
    pub healthcheck: Option<config::Health>,
    pub confidence: u8,
    pub bases: Vec<String>,
    pub run_steps: u32,
    pub service: Option<String>,
    pub image: Option<String>,
    pub config: bool,
    pub warnings: Vec<String>,
    pub runnable: bool,
    pub limits: Option<policy::Limits>,
}
#[derive(Default, Serialize)]
pub struct Overrides {
    pub name: Option<String>,
    pub port: Option<u16>,
    pub cpu: Option<f64>,
    pub memory: Option<u64>,
}

impl Plan {
    pub fn base(&self) -> Result<String> {
        match self.language.as_str() {
            "Node.js" => Ok(format!(
                "node:{}-bookworm-slim",
                self.version.as_deref().unwrap_or("22")
            )),
            "Static" => Ok("python:3.12-alpine".into()),
            "Python" => Ok(format!(
                "python:{}-slim",
                self.version.as_deref().unwrap_or("3.12")
            )),
            _ => bail!("No generated Dockerfile for {}", self.language),
        }
    }
    pub fn runtime(&self) -> String {
        match &self.version {
            Some(v) => format!("{} {}", self.language, v),
            None => self.language.clone(),
        }
    }
    pub fn template(&self) -> Config {
        Config {
            version: 1,
            services: Default::default(),
            healthcheck: None,
            migrations: None,
            name: Some(self.name.clone()),
            runtime: config::Runtime {
                language: Some(match self.language.as_str() {
                    "Node.js" => "node".into(),
                    s => s.to_lowercase(),
                }),
                version: self.version.clone(),
                package_manager: self.manager.clone(),
            },
            build: config::Build {
                install: self.install.clone(),
                command: self.build.clone(),
            },
            start: config::Start {
                command: self.start.clone(),
                port: self.internal_port,
            },
            environment: self
                .environment
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        config::Rule {
                            required: v.required,
                            secret: v.secret,
                            generate: v.generate,
                            default: None,
                            from: None,
                        },
                    )
                })
                .collect(),
            resources: config::Resources {
                memory: Some("1G".into()),
                cpu: Some(1.0),
            },
        }
    }
}

pub fn read(dir: &Path, file: &str) -> Result<Option<String>> {
    let p = dir.join(file);
    if !p.is_file() {
        return Ok(None);
    }
    ensure!(
        fs::metadata(&p)?.len() <= 2 * 1024 * 1024,
        "Analysis file too large. Limit manifest and source files to 2 MiB"
    );
    let bytes = fs::read(p)?;
    Ok(Some(
        String::from_utf8_lossy(&bytes)
            .trim_start_matches('\u{feff}')
            .to_owned(),
    ))
}

pub fn candidates(root: &Path) -> Result<Vec<PathBuf>> {
    let mut list = BTreeSet::new();
    let mut html = BTreeSet::new();
    fn visit(
        root: &Path,
        path: &Path,
        depth: u8,
        apps: &mut BTreeSet<PathBuf>,
        html: &mut BTreeSet<PathBuf>,
    ) -> Result<()> {
        if depth > 5 {
            return Ok(());
        }
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let ty = entry.file_type()?;
            if ty.is_dir() {
                let n = entry.file_name();
                let n = n.to_string_lossy();
                if n.starts_with('.')
                    || matches!(
                        n.as_ref(),
                        "dist"
                            | "node_modules"
                            | "target"
                            | "vendor"
                            | "__pycache__"
                            | "coverage"
                            | "build"
                            | "test-sites"
                            | "__tests__"
                            | "fixtures"
                    )
                {
                    continue;
                }
                visit(root, &entry.path(), depth + 1, apps, html)?;
                continue;
            }
            let n = entry.file_name();
            let n = n.to_string_lossy();
            let rel = path.strip_prefix(root)?;
            let dir = if rel.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                rel.to_owned()
            };
            if n == "index.html" {
                html.insert(dir);
            } else if MARKERS.contains(&n.as_ref())
                || COMPOSE.contains(&n.as_ref())
                || n.ends_with(".csproj")
                || n.ends_with(".fsproj")
                || n.ends_with(".sln")
            {
                apps.insert(dir);
            }
        }
        Ok(())
    }
    visit(root, root, 0, &mut list, &mut html)?;
    for dir in html {
        if !list
            .iter()
            .any(|d| d == Path::new(".") || dir.starts_with(d))
        {
            list.insert(dir);
        }
    }
    if list.len() > 1
        && let Some(data) = read(root, "package.json")?
        && let Ok(pkg) = serde_json::from_str::<serde_json::Value>(&data)
        && (pkg.get("workspaces").is_some()
            || ["pnpm-workspace.yaml", "turbo.json", "nx.json"]
                .iter()
                .any(|f| root.join(f).exists()))
        && pkg["scripts"]["start"].is_null()
        && pkg["scripts"]["dev"].is_null()
    {
        list.remove(Path::new("."));
    }
    if list.len() > 1 {
        let mut supported = Vec::new();
        for dir in &list {
            let path = root.join(dir);
            if let Ok(files) = files(&path)
                && let Ok(plan) = detect(&path, "app", &files, &Overrides::default())
                && plan.runnable
            {
                supported.push(dir.clone());
            }
        }
        if supported.len() == 1 {
            return Ok(supported);
        }
    }
    if list.is_empty() {
        list.insert(PathBuf::from("."));
    }
    Ok(list.into_iter().collect())
}

pub fn files(root: &Path) -> Result<Vec<String>> {
    let mut result = vec![];
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in fs::read_dir(dir)? {
            let path = e?.path();
            let meta = fs::symlink_metadata(&path)?;
            ensure!(
                !policy::is_link(&meta),
                policy::Policy("symbolic links".into())
            );
            if meta.is_dir() {
                stack.push(path);
            } else {
                result.push(
                    path.strip_prefix(root)?
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    result.sort();
    Ok(result)
}

pub fn detect(dir: &Path, fallback: &str, files: &[String], opt: &Overrides) -> Result<Plan> {
    let cfg = read(dir, "capsule.yaml")?
        .map(|s| Config::parse(&s))
        .transpose()?
        .unwrap_or_default();
    let mut plan = Plan {
        name: fallback.to_owned(),
        config: cfg.version == 1,
        limits: Some(cfg.limits(opt.memory, opt.cpu)?),
        ..Plan::default()
    };
    let compose: Vec<_> = COMPOSE.iter().filter(|n| dir.join(n).is_file()).collect();
    ensure!(
        compose.len() <= 1,
        "Multiple Compose files. Keep only the intended definition"
    );
    if let Some(file) = compose.first() {
        plan.framework = Some("Compose".into());
        docker::compose(
            &mut plan,
            &read(dir, file)?.context("Missing Compose document")?,
        )?;
    }
    if plan.service.is_some() || dir.join("Dockerfile").is_file() {
        plan.language = "Docker".into();
        docker::analyze(&mut plan, dir)?;
        ensure!(
            cfg.build.install.is_none() && cfg.build.command.is_none(),
            "Configure Docker build steps in Dockerfile"
        );
    } else {
        let kind = cfg.runtime.language.as_deref().map(str::to_ascii_lowercase);
        let has = |file: &str| dir.join(file).is_file();
        let kind = kind.as_deref().unwrap_or_else(|| {
            if has("package.json") {
                "node"
            } else if [
                "requirements.txt",
                "pyproject.toml",
                "Pipfile",
                "poetry.lock",
            ]
            .iter()
            .any(|n| has(n))
            {
                "python"
            } else if has("Cargo.toml") {
                "rust"
            } else if has("go.mod") {
                "go"
            } else if has("pom.xml") || has("build.gradle") {
                "java"
            } else if has("composer.json") || has("index.php") {
                "php"
            } else if has("Gemfile") {
                "ruby"
            } else if files
                .iter()
                .any(|f| f.ends_with(".csproj") || f.ends_with(".fsproj") || f.ends_with(".sln"))
            {
                ".net"
            } else if has("index.html") {
                "static"
            } else {
                "unknown"
            }
        });
        match kind {
            "node" | "node.js" => languages::node(&mut plan, dir, &cfg)?,
            "python" => languages::python(&mut plan, dir, files, &cfg)?,
            "static" => {
                ensure!(has("index.html"), "Static sites require index.html");
                plan.language = "Static".into();
                let port = cfg.start.port.unwrap_or(8000);
                plan.internal_port = Some(port);
                plan.start = Some(format!("python -m http.server {port} --bind 0.0.0.0"));
                plan.confidence = 98;
            }
            other => {
                plan.language = match other {
                    "rust" => "Rust",
                    "go" => "Go",
                    "java" => "Java",
                    "php" => "PHP",
                    "ruby" => "Ruby",
                    ".net" | "dotnet" => ".NET",
                    "unknown" => "Unknown",
                    _ => bail!("Invalid runtime.language"),
                }
                .into();
                plan.confidence = if other == "unknown" { 0 } else { 90 };
                plan.warnings.push("Detection only. Supply a supported Dockerfile with EXPOSE for automatic launch.".into());
            }
        }
        if cfg.build.install.is_some() {
            plan.install = cfg.build.install.clone();
        }
        if cfg.build.command.is_some() {
            plan.build = cfg.build.command.clone();
        }
    }
    if let Some(cmd) = &cfg.start.command {
        plan.start = Some(cmd.clone());
    }
    plan.name = if let Some(n) = opt.name.as_ref().or(cfg.name.as_ref()) {
        policy::name(n)?
    } else {
        let safe: String = plan
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                    c
                } else {
                    '-'
                }
            })
            .skip_while(|c| !c.is_ascii_alphanumeric())
            .take(63)
            .collect();
        if safe.is_empty() {
            "app".to_owned()
        } else {
            safe
        }
    };
    plan.internal_port = cfg.start.port.or(plan.internal_port);
    plan.external_port = opt.port.or(plan.external_port).or(plan.internal_port);
    for p in [plan.internal_port, plan.external_port]
        .into_iter()
        .flatten()
    {
        policy::port(&p.to_string())?;
    }
    plan.runnable = plan.internal_port.is_some()
        && (plan.language == "Docker"
            || (plan.start.is_some()
                && matches!(plan.language.as_str(), "Static" | "Python" | "Node.js")));
    if !plan.runnable {
        plan.warnings.push("No unambiguous HTTP launch plan. Select --path or set start.command and start.port in capsule.yaml.".into());
    }
    if plan.language != "Docker" && plan.runnable {
        plan.bases.push(plan.base()?);
    }
    Ok(plan)
}

pub fn analyze_env(plan: &mut Plan, dir: &Path, files: &[String]) -> Result<()> {
    let cfg = read(dir, "capsule.yaml")?
        .map(|s| Config::parse(&s))
        .transpose()?
        .unwrap_or_default();
    plan.environment = env::discover(dir, files, &cfg, std::mem::take(&mut plan.environment))?;
    let mut scanner = capsule_services::detect::Scanner::default();
    for (kind, settings) in &cfg.services {
        ensure!(
            !plan.configured.iter().any(|s| s.kind == *kind),
            "Duplicate Compose and capsule.yaml service"
        );
        plan.configured
            .push(capsule_services::Service::new(*kind, settings, &plan.name)?);
    }
    for spec in &plan.configured {
        scanner.add(
            Some(spec.kind),
            capsule_services::detect::Confidence::Confirmed,
            if spec.alias.is_some() {
                "Compose"
            } else {
                "capsule.yaml"
            },
            "declared service",
        );
    }
    scanner.scan(files, |p| read(dir, p))?;
    plan.infrastructure = scanner.finish(
        plan.environment
            .iter()
            .filter(|(_, v)| v.scope == "Runtime")
            .map(|(k, _)| k.clone()),
    );
    plan.services = plan
        .infrastructure
        .iter()
        .map(|f| f.kind.map_or("Database", |k| k.provider().title).into())
        .collect();
    plan.migration = if let Some(m) = &cfg.migrations {
        Some(capsule_services::migrations::Migration::new(
            "Custom", &m.command,
        )?)
    } else {
        capsule_services::migrations::detect(
            files,
            &read(dir, "package.json")?.unwrap_or_default(),
            &read(dir, "Cargo.toml")?.unwrap_or_default(),
        )?
    };
    plan.healthcheck = cfg.healthcheck;
    if plan.language == "Python" {
        let deps = format!(
            "{} {}",
            read(dir, "requirements.txt")?.unwrap_or_default(),
            read(dir, "pyproject.toml")?.unwrap_or_default()
        )
        .to_lowercase();
        if deps.contains("sqlalchemy") {
            plan.sql_driver = if deps.contains("asyncpg") {
                Some("postgresql+asyncpg")
            } else if deps.contains("psycopg") && !deps.contains("psycopg2") {
                Some("postgresql+psycopg")
            } else if deps.contains("pymysql") {
                Some("mysql+pymysql")
            } else {
                None
            }
            .map(str::to_owned);
        }
    }
    if plan
        .environment
        .keys()
        .any(|k| k.starts_with("VITE_") || k.starts_with("NEXT_PUBLIC_"))
    {
        plan.warnings.push("Browser variables may require a build-time value. Capsule supplies values only at runtime.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_limits_and_secret_policy() -> Result<()> {
        let config = Config::parse("version: 1\nresources: {cpu: 0.5, memory: 2G}")?;
        assert_eq!(config.limits(None, Some(3.0))?.cpu, 3.0);
        assert_eq!(config.limits(None, None)?.memory, 2 << 30);
        for cfg in [
            "version: 3",
            "version: 1\nprivileged: true",
            "version: 1\nenvironment: {API_KEY: {generate: true}}",
            "version: 1\nenvironment: {DB_PASSWORD: {default: unsafe}}",
            "version: 1\nstart: {port: 0}",
        ] {
            assert!(Config::parse(cfg).is_err(), "{cfg}");
        }
        Ok(())
    }
    #[test]
    fn env_parser() {
        let vars = env::dotenv("export FOO='hello world'\nURL=fragment#value\nA=4 # comment");
        assert!(vars.is_ok_and(|v| v["FOO"] == "hello world"
            && v["URL"] == "fragment#value"
            && v["A"] == "4"));
        assert!(env::dotenv("foo-bar=1").is_err());
    }
    #[test]
    fn compose_deny_unknown() {
        for raw in [
            "include: [/tmp/unsafe]",
            "services: {a: {image: alpine, privileged: true}}",
            "services: {a: {image: alpine, volumes: [/tmp]}}",
            "services: {a: {build: {context: ., ssh: default}}}",
        ] {
            assert!(docker::compose(&mut Plan::default(), raw).is_err());
        }
    }
}
