use super::*;
use semver::{Version, VersionReq};

enum Entry<'a> {
    Script(&'a str, &'a str),
    File(&'a str),
    PythonModule(&'a str),
}

fn entry(command: &str) -> Result<Entry<'_>> {
    policy::argv(command)?;
    let tokens = command.split_ascii_whitespace().collect::<Vec<_>>();
    match tokens.as_slice() {
        [manager, "run", name] | [manager, name @ "start"]
            if matches!(*manager, "npm" | "pnpm" | "yarn") =>
        {
            ensure!(
                name.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-:.".contains(&b)),
                "Choose a package script name without flags"
            );
            Ok(Entry::Script(manager, name))
        }
        [runtime, path] if matches!(*runtime, "python" | "python3" | "node") => {
            safe_path(path)?;
            ensure!(
                !path.starts_with('-')
                    && if *runtime == "node" {
                        path.ends_with(".js") || path.ends_with(".mjs") || path.ends_with(".cjs")
                    } else {
                        path.ends_with(".py")
                    },
                "Select an existing project entrypoint"
            );
            Ok(Entry::File(path))
        }
        [
            "python",
            "-m",
            "uvicorn",
            app,
            "--host",
            "0.0.0.0",
            "--port",
            port,
        ]
        | [
            "python",
            "-m",
            "flask",
            "--app",
            app,
            "run",
            "--host",
            "0.0.0.0",
            "--port",
            port,
        ] => {
            policy::port(port)?;
            let (module, symbol) = app.split_once(':').context("Expected module:application")?;
            policy::key(symbol)?;
            for part in module.split('.') {
                policy::key(part)?;
            }
            Ok(Entry::PythonModule(module))
        }
        _ => bail!(
            "Use an existing package script, application entry file or supported Python web module"
        ),
    }
}

pub(super) fn command(cmd: &str) -> Result<()> {
    entry(cmd)?;
    Ok(())
}

// Never infer safety just from the first word of a command. For example,
// "node --eval=..." and "node scripts/migrate.js" both begin with node.
fn standard_script(root: &Path, body: &str, build: bool) -> bool {
    if policy::argv(body).is_err() {
        return false;
    }
    let tokens = body.split_ascii_whitespace().collect::<Vec<_>>();
    if build {
        return matches!(
            tokens.as_slice(),
            ["tsc" | "webpack"] | ["vite" | "next" | "react-scripts" | "nuxt", "build"]
        );
    }
    match tokens.as_slice() {
        ["node" | "tsx", file] => {
            let basename = file.strip_prefix("src/").unwrap_or(file);
            matches!(
                basename.split_once('.'),
                Some((
                    "server" | "app" | "index" | "main",
                    "js" | "mjs" | "cjs" | "ts"
                ))
            ) && root.join(file).is_file()
        }
        ["vite"]
        | ["vite", "preview"]
        | ["next" | "nuxt", "start" | "dev"]
        | ["react-scripts", "start"] => true,
        _ => false,
    }
}

fn validate_command(root: &Path, cmd: &str, build: bool) -> Result<bool> {
    match entry(cmd)? {
        Entry::Script(manager, name) => {
            let package = package(root)?;
            let scripts = &package["scripts"];
            let body = scripts[name]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .context("The proposed script does not exist in package.json")?;
            // An alternate script or custom lifecycle hook requires review, even
            // when the script was already present in the input repository.
            let simple = standard_script(root, body, build);
            let expected = if build {
                matches!(name, "build" | "compile")
            } else {
                matches!(name, "dev" | "start" | "preview" | "serve")
            };
            Ok(simple
                && expected
                && scripts.get(format!("pre{name}")).is_none()
                && scripts.get(format!("post{name}")).is_none()
                && plan(root).is_ok_and(|p| p.manager.as_deref() == Some(manager)))
        }
        Entry::File(path) => {
            ensure!(
                !build && root.join(path).is_file(),
                "Select an existing start file"
            );
            Ok(false)
        }
        Entry::PythonModule(module) => {
            ensure!(
                !build
                    && root
                        .join(format!("{}.py", module.replace('.', "/")))
                        .is_file(),
                "Selected Python application module is missing"
            );
            Ok(false)
        }
    }
}

fn compatible(root: &Path, kind: &str, version: &str) -> Result<bool> {
    let (constraint, full) = if kind == "node" {
        let package = package(root)?;
        (
            package["engines"]["node"].as_str().map(str::to_owned),
            format!("{version}.0.0"),
        )
    } else {
        ensure!(
            root.join("requirements.txt").is_file() || root.join("pyproject.toml").is_file(),
            "Missing Python manifest"
        );
        let project = read(root, "pyproject.toml")?.unwrap_or_default();
        let data = toml::from_str::<toml::Value>(&project)
            .map_err(|_| anyhow::anyhow!("Check pyproject.toml syntax"))?;
        (
            data.get("project")
                .and_then(|v| v.get("requires-python"))
                .and_then(|v| v.as_str())
                .map(str::to_owned),
            format!("{version}.0"),
        )
    };
    let Some(range) = constraint else {
        return Ok(true);
    };
    let bytes = range
        .trim()
        .replace(".x", ".*")
        .replace(' ', ",")
        .replace(",,", ",");
    let Ok(req) = VersionReq::parse(&bytes) else {
        return Ok(false);
    };
    Ok(req.matches(&Version::parse(&full)?))
}

pub(super) fn update(root: &Path, c: &Change) -> Result<(String, bool)> {
    let raw = read(root, "capsule.yaml")?;
    let mut cfg = if let Some(source) = &raw {
        Config::parse(source)?;
        serde_yaml_ng::from_str::<Value>(source)
            .map_err(|_| anyhow::anyhow!("Invalid capsule.yaml structure"))?
    } else {
        json!({"version":2})
    };
    ensure!(
        cfg.is_object()
            && ["start", "build", "runtime", "services", "environment"]
                .iter()
                .all(|k| cfg.get(k).is_none_or(Value::is_object)),
        "Expected capsule.yaml section mappings"
    );
    let before = cfg.clone();
    let t = c.target.as_str();
    let v = c.value.as_str();
    let field = match c.kind.as_str() {
        "update_runtime" => "runtime.version",
        "update_start_command" => "start.command",
        "update_build_command" => "build.command",
        "update_port" => "start.port",
        "update_capsule_config" => t,
        "configure_managed_service" => "services",
        "suggest_environment_variable" => "environment",
        _ => bail!("Use an allowed configuration change"),
    };
    let automatic = match field {
        "runtime.version" => {
            let kind = if v.contains('.') { "python" } else { "node" };
            ensure!(
                !root.join("Dockerfile").exists()
                    && cfg["runtime"]["language"]
                        .as_str()
                        .is_none_or(|lang| lang == "node.js" && kind == "node" || lang == kind),
                "Runtime changes require a matching generated project"
            );
            // A runtime change must not silently switch a mixed Node/Python
            // repository to another application's build and package manager.
            let automatic_language = cfg["runtime"]["language"].is_string()
                || kind == "node"
                || !root.join("package.json").is_file();
            let auto = compatible(root, kind, v)? && automatic_language;
            cfg["runtime"]["version"] = json!(v);
            cfg["runtime"]["language"] = json!(kind);
            auto
        }
        "runtime.packageManager" => {
            cfg["runtime"]["packageManager"] = json!(v);
            false
        }
        "start.port" => {
            let auto = cfg["start"]["port"].is_null()
                && !root.join("Dockerfile").exists()
                && !detect::COMPOSE.iter().any(|file| root.join(file).exists());
            cfg["start"]["port"] = json!(policy::port(v)?);
            auto
        }
        "build.command" | "start.command" => {
            let building = field == "build.command";
            let auto = validate_command(root, v, building)?;
            cfg[if building { "build" } else { "start" }]["command"] = json!(v);
            auto
        }
        "services" => {
            ensure!(
                cfg["services"][t].is_null(),
                "Change an existing service manually to keep its data"
            );
            cfg["version"] = json!(2);
            cfg["services"][t] = json!({"version":v});
            false
        }
        "environment" => {
            ensure!(
                cfg["environment"][t].is_null(),
                "Preserve existing variable bindings and requirements"
            );
            cfg["environment"][t] = json!({"required":v=="required","secret":policy::secret(t)});
            false
        }
        _ => bail!("Cannot edit this Capsule configuration field"),
    };
    ensure!(before != cfg, "Requested configuration is already in place");
    let text = serde_yaml_ng::to_string(&cfg)?;
    crate::validate_schema(&text)?;
    Ok((text, automatic))
}
