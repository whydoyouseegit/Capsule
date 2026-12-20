//! Detect runners statically and execute only an approved plan in disposable containers.
use super::*;
use capsule_context::Redactor;
use capsule_runtime::project_tests::Runner;
use capsule_services::{Service, detect::Confidence};
use serde::Deserialize;
use std::time::Duration;
use tokio::time::timeout;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TestCommand {
    pub tool: String,
    pub command: String,
    pub script: Option<String>,
    pub memory: u64,
    pub cpu: f64,
    pub pids: i64,
    pub services: Vec<String>,
    pub fingerprint: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TestResult {
    pub test: TestCommand,
    pub duration_ms: u64,
    pub passed: bool,
    pub exit_code: i64,
    pub output: String,
}

fn runners(root: &Path, files: &[String]) -> Result<Vec<(Runner, Option<String>)>> {
    let mut out = vec![];
    if let Some(raw) = detect::read(root, "package.json")? {
        let pkg: serde_json::Value =
            serde_json::from_str(&raw).context("Cannot detect tests in invalid package.json")?;
        if let Some(test) = pkg["scripts"]["test"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.contains("Error: no test specified"))
        {
            let pm = pkg["packageManager"]
                .as_str()
                .and_then(|p| p.split('@').next());
            let runner = match pm {
                Some("pnpm") => Runner::Pnpm,
                Some("yarn") => Runner::Yarn,
                Some("npm") => Runner::Npm,
                _ if root.join("pnpm-lock.yaml").is_file() => Runner::Pnpm,
                _ if root.join("yarn.lock").is_file() => Runner::Yarn,
                _ => Runner::Npm,
            };
            // Some package managers automatically invoke lifecycle hooks.
            // Include these in the review and watch-mode change detection.
            let mut preview = test.to_owned();
            for hook in ["pretest", "posttest"] {
                if let Some(script) = pkg["scripts"][hook]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                {
                    preview.push_str(&format!("  [{hook}] {script}"));
                }
            }
            let safe = Redactor::new(&[]).clean(&preview);
            ensure!(safe.len() <= 2048, "Test script exceeds the preview limit");
            out.push((runner, Some(safe)));
        } else {
            for (name, runner) in [("vitest", Runner::Vitest), ("jest", Runner::Jest)] {
                if ["dependencies", "devDependencies"]
                    .iter()
                    .any(|k| pkg[*k][name].is_string())
                    && files.iter().any(|f| {
                        f.contains(".test.")
                            || f.contains(".spec.")
                            || f.starts_with(&format!("{name}.config."))
                            || f.contains("__tests__/")
                    })
                {
                    out.push((runner, None));
                }
            }
        }
    }
    let python = files
        .iter()
        .filter(|f| {
            f.ends_with(".py")
                && f.rsplit('/')
                    .next()
                    .is_some_and(|p| p.starts_with("test") || p.ends_with("_test.py"))
        })
        .collect::<Vec<_>>();
    if !python.is_empty() {
        let mut pytest = root.join("pytest.ini").is_file();
        for f in [
            "requirements.txt",
            "requirements-dev.txt",
            "pyproject.toml",
            "setup.cfg",
        ] {
            pytest |=
                detect::read(root, f)?.is_some_and(|s| s.to_ascii_lowercase().contains("pytest"));
        }
        let mut unittest = false;
        for f in python.into_iter().take(128) {
            if let Some(s) = detect::read(root, f)? {
                pytest |= s.contains("import pytest") || s.contains("from pytest ");
                unittest |= s.contains("import unittest") || s.contains("from unittest ");
            }
        }
        if pytest {
            out.push((Runner::Pytest, None));
        } else if unittest {
            out.push((Runner::Unittest, None));
        }
    }
    if let Some(toml) = detect::read(root, "Cargo.toml")? {
        let manifest = toml.parse::<toml::Table>().context("Invalid Cargo.toml")?;
        if manifest.contains_key("package") || manifest.contains_key("workspace") {
            out.push((Runner::Cargo, None));
        }
    }
    if root.join("go.mod").is_file() && files.iter().any(|f| f.ends_with("_test.go")) {
        out.push((Runner::Go, None));
    }
    Ok(out)
}

pub async fn original(origin: &Origin, offline: bool) -> Result<Snapshot> {
    let req = Request {
        source: origin
            .repository_url
            .clone()
            .unwrap_or_else(|| origin.source.clone()),
        commit: origin.repository_url.as_ref().and(origin.commit.clone()),
        offline,
        ..Default::default()
    };
    let src = source::parse(&req.source)?;
    ensure!(
        matches!(src, Source::GitHub(_)) == origin.repository_url.is_some(),
        "Source type changed. Check the original project path"
    );
    let exclude = store::root()?.canonicalize().ok();
    let mut snapshot = cache::snapshot(src, &req, exclude.as_deref()).await?.0;
    snapshot.select(Path::new(&origin.path))?;
    Ok(snapshot)
}

pub fn inspect(root: &Path, name: &str, deployment: Option<&Deployment>) -> Result<Plan> {
    let files = detect::files(root)?;
    let mut plan = detect::detect(root, name, &files, &Default::default())?;
    detect::analyze_env(&mut plan, root, &files)?;
    if let Some(d) = deployment {
        plan.limits = Some(d.limits.clone());
        plan.internal_port = Some(d.internal_port);
        plan.external_port = Some(d.external_port);
        for service in &d.services {
            plan.configured
                .retain(|spec| spec.kind.cache() != service.spec.kind.cache());
            plan.configured.push(service.spec.clone());
        }
    }
    for cache in [false, true] {
        let mut kinds = plan
            .infrastructure
            .iter()
            .filter(|f| f.confidence >= Confidence::High)
            .filter_map(|f| f.kind)
            .filter(|k| k.cache() == cache);
        if !plan.configured.iter().any(|s| s.kind.cache() == cache)
            && let Some(kind) = kinds.next()
            && kinds.next().is_none()
        {
            plan.configured
                .push(Service::parse(kind.name(), &plan.name)?);
        }
    }
    for spec in &mut plan.configured {
        spec.persistent = false;
    }
    Ok(plan)
}

fn jobs(root: &Path, plan: &Plan, image: &str) -> Result<Vec<(Runner, TestCommand)>> {
    let limits = plan.limits.as_ref().context("Missing resource limits")?;
    let fingerprint = format!("{}:{image}", cache::fingerprint(root)?);
    let list = plan
        .configured
        .iter()
        .map(|s| s.image())
        .collect::<Vec<_>>();
    Ok(runners(root, &detect::files(root)?)?
        .into_iter()
        .map(|(r, script)| {
            let tool = match r {
                Runner::Vitest => "Vitest",
                Runner::Jest => "Jest",
                Runner::Pytest => "pytest",
                Runner::Unittest => "unittest",
                Runner::Cargo => "Cargo",
                Runner::Go => "Go",
                _ if script.as_ref().is_some_and(|s| s.contains("vitest")) => "Vitest",
                _ if script.as_ref().is_some_and(|s| s.contains("jest")) => "Jest",
                Runner::Npm => "npm",
                Runner::Pnpm => "pnpm",
                Runner::Yarn => "yarn",
            };
            (
                r,
                TestCommand {
                    tool: tool.into(),
                    command: r.command().into(),
                    script,
                    memory: limits.memory,
                    cpu: limits.cpu,
                    pids: limits.pids,
                    services: list.clone(),
                    fingerprint: fingerprint.clone(),
                },
            )
        })
        .collect())
}

pub fn commands(root: &Path, plan: &Plan, image: &str) -> Result<Vec<TestCommand>> {
    Ok(jobs(root, plan, image)?
        .into_iter()
        .map(|(_, cmd)| cmd)
        .collect())
}

/// Limit one disposable job. Callers await cleanup outside the select so a
/// cancellation signal cannot discard an in-progress cleanup future.
pub async fn bounded<T>(
    stage: &str,
    seconds: u64,
    job: impl Future<Output = Result<T>>,
) -> Result<T> {
    let token = management::CANCEL
        .try_with(Clone::clone)
        .unwrap_or_default();
    tokio::select! {
        biased;
        _=token.cancelled()=>bail!("{stage} cancelled"),
        _=tokio::signal::ctrl_c()=>bail!("Ctrl+C interrupted {stage}"),
        outcome=timeout(Duration::from_secs(seconds),job)=>outcome.with_context(||format!("{stage} timed out after {seconds}s"))?
    }
}

pub struct Sandbox {
    pub engine: Engine,
    pub d: Deployment,
    active: bool,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if self.active
            && let Ok(rt) = tokio::runtime::Handle::try_current()
        {
            let (engine, d) = (self.engine.clone(), self.d.clone());
            rt.spawn(async move {
                let _ = engine.cleanup(&d, true).await;
            });
        }
    }
}

impl Sandbox {
    pub fn new(engine: Engine, plan: &Plan) -> Result<Self> {
        let d = Deployment::new(Uuid::new_v4().to_string(), Uuid::new_v4().to_string(), plan)?;
        Ok(Self {
            engine,
            d,
            active: true,
        })
    }

    pub async fn cleanup(&mut self) -> Result<()> {
        self.engine.cleanup(&self.d, true).await?;
        self.active = false;
        Ok(())
    }

    pub async fn provision(&mut self, plan: &Plan, config: &Path) -> Result<Values> {
        let mut values = Values::new();
        let mut variables = plan.environment.clone();
        for (k, v) in &mut variables {
            if v.scope == "Test" {
                v.scope = "Runtime".into();
            }
            if policy::can_generate(k) && v.scope == "Runtime" {
                values.insert(k.clone(), store::generate());
            }
        }
        if !plan.configured.is_empty() && self.d.network_id.is_empty() {
            self.engine.test_network(&mut self.d).await?;
        }
        for spec in &plan.configured {
            ensure!(!spec.persistent, "Persistent test data is forbidden");
            let mut item = services::bind(spec.clone(), &mut variables, &mut values, true)?;
            if let Some(driver) = &plan.sql_driver
                && let Some((scheme, _)) = driver.split_once('+')
            {
                for (key, field) in &item.service.bindings {
                    if field == "url"
                        && let Some(url) = values.get_mut(key)
                        && url.starts_with(&format!("{scheme}://"))
                    {
                        *url = url.replacen(scheme, driver, 1);
                    }
                }
            }
            self.d.services.push(item.service.clone());
            self.engine
                .provision(&self.d, &mut item.service, item.env, config)
                .await?;
            self.d.services.pop();
            self.d.services.push(item.service);
        }
        values.insert("PORT".into(), self.d.internal_port.to_string());
        Ok(values)
    }
}

pub async fn run_suite(
    root: &Path,
    plan: &Plan,
    image: &str,
    approved: &[TestCommand],
    engine: &Engine,
) -> Result<Vec<TestResult>> {
    let jobs = jobs(root, plan, image)?;
    ensure!(
        jobs.iter().map(|(_, c)| c).eq(approved),
        "Test plan or source changed. Review the new command and resources"
    );
    let mut results = vec![];
    for (runner, test) in jobs {
        let start = Instant::now();
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("suite");
        source::copy_tree(root, &source, None, true)?;
        let config = temp.path().join("client");
        fs::create_dir(&config)?;
        let mut sandbox = Sandbox::new(engine.clone(), plan)?;
        sandbox.d.image_id = image.into();
        sandbox.d.image_owned = false;
        let result = bounded("Project test", 600, async {
            let values = sandbox.provision(plan, &config).await?;
            let known = values
                .values()
                .filter(|v| v.len() >= 12)
                .cloned()
                .collect::<Vec<_>>();
            let (exit_code, raw) = engine
                .run_test(&mut sandbox.d, runner, &values, &source, &config)
                .await?;
            let text = Redactor::new(&known).clean(&raw);
            let output =
                text[text.ceil_char_boundary(text.len().saturating_sub(16384))..].to_string();
            Ok(TestResult {
                test,
                exit_code,
                passed: exit_code == 0,
                duration_ms: start.elapsed().as_millis() as u64,
                output,
            })
        })
        .await;
        sandbox.cleanup().await?;
        results.push(result?);
    }
    Ok(results)
}
