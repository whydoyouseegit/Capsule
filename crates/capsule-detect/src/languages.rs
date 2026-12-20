use super::{Config, Plan, read};
use anyhow::{Context, Result, bail, ensure};
use capsule_security as policy;
use regex::Regex;
use std::path::Path;

pub fn runtime_version(raw: &str, node: bool) -> Result<String> {
    let s = raw.trim().trim_start_matches('v');
    if node && matches!(s, "lts/*" | "node" | "*") {
        return Ok("22".into());
    }
    let exact = Regex::new(r"^\d{1,2}(?:\.\d{1,2}){0,2}$")?;
    let v = if exact.is_match(s) {
        s.to_owned()
    } else {
        let requirement = s
            .replace(".*", "")
            .replace(".x", "")
            .replace(" ", ",")
            .replace(",,", ",");
        let req = semver::VersionReq::parse(&requirement)
            .context("Unsupported runtime range. Set a numeric runtime.version in capsule.yaml")?;
        let versions = if node {
            vec!["22", "24", "20", "26", "18", "16", "14"]
        } else {
            vec!["3.12", "3.13", "3.11", "3.14", "3.10", "3.9"]
        };
        versions
            .into_iter()
            .find(|v| {
                let full = if node {
                    format!("{v}.0.0")
                } else {
                    format!("{v}.0")
                };
                semver::Version::parse(&full).is_ok_and(|ver| req.matches(&ver))
            })
            .context("No matching runtime. Set runtime.version in capsule.yaml")?
            .to_owned()
    };
    ensure!(
        node || v.starts_with("3."),
        "Use a Python 3 minor version such as 3.12"
    );
    Ok(v)
}

pub fn node(plan: &mut Plan, dir: &Path, cfg: &Config) -> Result<()> {
    let data = read(dir, "package.json")?.context("Node.js requires package.json")?;
    let pkg: serde_json::Value = serde_json::from_str(&data).context("Invalid package.json")?;
    if let Some(name) = pkg["name"].as_str() {
        plan.name = name.rsplit('/').next().unwrap_or(name).into();
    }
    plan.language = "Node.js".into();
    let version = cfg
        .runtime
        .version
        .clone()
        .or(read(dir, ".nvmrc")?)
        .or(read(dir, ".node-version")?)
        .or_else(|| pkg["engines"]["node"].as_str().map(str::to_owned));
    plan.version = Some(runtime_version(version.as_deref().unwrap_or("22"), true)?);
    let lockfiles = [
        ("npm", "package-lock.json"),
        ("pnpm", "pnpm-lock.yaml"),
        ("yarn", "yarn.lock"),
    ];
    let locks: Vec<_> = lockfiles
        .iter()
        .filter(|(_, file)| dir.join(file).is_file())
        .map(|(n, _)| *n)
        .collect();
    let spec = pkg["packageManager"]
        .as_str()
        .and_then(|s| s.split_once('@'));
    let explicit = cfg
        .runtime
        .package_manager
        .as_deref()
        .or(spec.map(|(pm, _)| pm));
    ensure!(
        locks.len() <= 1 || explicit.is_some(),
        "Conflicting lock files. Select runtime.packageManager in capsule.yaml"
    );
    let pm = explicit.or_else(|| locks.first().copied()).unwrap_or("npm");
    let locked = locks.contains(&pm);
    ensure!(
        cfg.runtime.package_manager.is_some() || locked || locks.is_empty(),
        "packageManager conflicts with the lock file"
    );
    plan.manager = Some(pm.into());
    if let Some((n, v)) = spec
        && n == pm
    {
        let ver = semver::Version::parse(v).context("Invalid packageManager version")?;
        plan.manager_version = Some(ver.to_string());
    }
    let install = match (pm, locked) {
        ("npm", true) => "npm ci",
        ("npm", false) => "npm install",
        ("pnpm", true) => "pnpm install --frozen-lockfile",
        ("pnpm", false) => "pnpm install",
        ("yarn", true)
            if plan
                .manager_version
                .as_deref()
                .is_some_and(|v| !v.starts_with("1.")) =>
        {
            "yarn install --immutable"
        }
        ("yarn", true) => "yarn install --frozen-lockfile",
        ("yarn", false) => "yarn install",
        _ => bail!("Use npm, pnpm or yarn as runtime.packageManager"),
    };
    plan.install = Some(install.into());
    if !locked {
        plan.warnings
            .push("No matching dependency lock file. Dependency versions may change.".into());
    }
    let has =
        |d: &str| pkg["dependencies"].get(d).is_some() || pkg["devDependencies"].get(d).is_some();
    let script = |n: &str| {
        pkg["scripts"][n]
            .as_str()
            .is_some_and(|v| !v.trim().is_empty())
    };
    let mut port = cfg.start.port.unwrap_or(3000);
    if has("next") {
        plan.framework = Some("Next.js".into());
    } else if has("vite") {
        plan.framework = Some("Vite".into());
        port = cfg.start.port.unwrap_or(5173);
    } else if has("express") {
        plan.framework = Some("Express".into());
    }
    if script("build") {
        plan.build = Some(format!("{pm} run build"));
    }
    if has("next")
        && script("build")
        && pkg["scripts"]["start"].as_str().is_some_and(|s| {
            matches!(
                s,
                "next start -H 127.0.0.1" | "next start --hostname localhost"
            )
        })
    {
        plan.start = Some(format!(
            "./node_modules/.bin/next start -H 0.0.0.0 -p {port}"
        ));
    } else if script("start") {
        plan.start = Some(format!("{pm} run start"));
    } else if has("next") && script("build") {
        plan.start = Some("node node_modules/next/dist/bin/next start -H 0.0.0.0".into());
    } else if has("vite") {
        let mode = if script("build") { "preview " } else { "" };
        plan.start = Some(format!(
            "node node_modules/vite/bin/vite.js {mode}--host 0.0.0.0 --port {port} --strictPort"
        ));
    } else if script("dev") {
        plan.start = Some(format!("{pm} run dev"));
    } else if has("express") && dir.join("server.js").is_file() {
        plan.start = Some("node server.js".into());
    }
    if cfg.start.port.is_none() && !has("vite") {
        let listen =
            Regex::new(r"(?:\.listen\(\s*|process\.env\.PORT\s*(?:\|\||\?\?)\s*)([0-9]{2,5})\b")?;
        for file in [
            "server.js",
            "index.js",
            "app.js",
            "src/index.js",
            "src/server.js",
            "src/index.ts",
        ] {
            if let Some(s) = read(dir, file)?
                && let Some(cap) = listen.captures(&s)
            {
                port = policy::port(&cap[1])?;
                break;
            }
        }
    }
    plan.internal_port = Some(port);
    plan.confidence = if plan.start.is_some() { 95 } else { 45 };
    Ok(())
}

pub fn python(plan: &mut Plan, dir: &Path, files: &[String], cfg: &Config) -> Result<()> {
    plan.language = "Python".into();
    let project = read(dir, "pyproject.toml")?;
    let req = read(dir, "requirements.txt")?;
    let mut version = cfg
        .runtime
        .version
        .clone()
        .or(read(dir, ".python-version")?);
    if let Some(raw) = &project {
        let doc = toml::from_str::<toml::Value>(raw)
            .map_err(|_| anyhow::anyhow!("Invalid pyproject.toml. Check the TOML syntax"))?;
        if let Some(project) = doc.get("project") {
            if let Some(n) = project.get("name").and_then(|n| n.as_str()) {
                plan.name = n.into();
            }
            if version.is_none() {
                version = project
                    .get("requires-python")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned);
            }
        }
    }
    plan.version = Some(runtime_version(
        version.as_deref().unwrap_or("3.12"),
        false,
    )?);
    let pm = cfg
        .runtime
        .package_manager
        .as_deref()
        .unwrap_or(if req.is_some() {
            "requirements"
        } else if project.is_some() {
            "pip"
        } else {
            "pipenv"
        });
    let pm = if pm == "pip" && project.is_none() && req.is_some() {
        "requirements"
    } else {
        pm
    };
    plan.manager = Some(pm.into());
    plan.install = match pm {
        "requirements" if req.is_some() => {
            Some("pip install --no-cache-dir -r requirements.txt".into())
        }
        "pip" if project.is_some() => Some("pip install --no-cache-dir .".into()),
        "pipenv" | "poetry" => {
            plan.warnings.push(
                "Provide build.install or export requirements.txt to install dependencies.".into(),
            );
            None
        }
        _ => bail!("Use requirements with requirements.txt or pip with pyproject.toml"),
    };
    if dir.join("poetry.lock").is_file() {
        plan.warnings
            .push("pip uses pyproject.toml without enforcing poetry.lock.".into());
    }
    let deps = format!(
        "{} {}",
        req.unwrap_or_default(),
        project.unwrap_or_default()
    )
    .to_ascii_lowercase();
    let app =
        Regex::new(r"(?m)^\s*([a-zA-Z_]\w*)\s*(?::\s*\w+\s*)?=\s*(?:\w+\.)?(FastAPI|Flask)\s*\(")?;
    let mut targets = vec![];
    for file in files
        .iter()
        .filter(|s| s.ends_with(".py") && !s.starts_with("tests/"))
    {
        let Some(data) = read(dir, file)? else {
            continue;
        };
        for cap in app.captures_iter(&data) {
            let module = file.trim_end_matches(".py").replace('/', ".");
            if module
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.".contains(&b))
            {
                targets.push((format!("{module}:{}", &cap[1]), cap[2].to_owned()));
            }
        }
    }
    if targets.len() == 1 && plan.install.is_some() {
        let (target, framework) = &targets[0];
        let fast = framework == "FastAPI";
        let port = cfg.start.port.unwrap_or(if fast { 8000 } else { 5000 });
        plan.framework = Some(framework.clone());
        plan.internal_port = Some(port);
        if fast
            && !deps.contains("uvicorn")
            && !deps.contains("fastapi[standard]")
            && !deps.contains("fastapi[all]")
        {
            plan.warnings
                .push("Add uvicorn to project dependencies or specify start.command.".into());
        } else {
            plan.start = Some(if fast {
                format!("python -m uvicorn {target} --host 0.0.0.0 --port {port}")
            } else {
                format!("python -m flask --app {target} run --host 0.0.0.0 --port {port}")
            });
        }
    } else if deps.contains("fastapi") {
        plan.framework = Some("FastAPI".into());
    } else if deps.contains("flask") {
        plan.framework = Some("Flask".into());
    }
    plan.confidence = if plan.start.is_some() { 95 } else { 45 };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_version_constraints() -> Result<()> {
        assert_eq!(runtime_version("v22.1.0", true)?, "22.1.0");
        assert_eq!(runtime_version(">=20 <22", true)?, "20");
        assert_eq!(runtime_version(">=3.11,<3.13", false)?, "3.12");
        assert!(runtime_version("22\nRUN echo unsafe", true).is_err());
        Ok(())
    }
}
