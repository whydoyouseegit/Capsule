use super::{Plan, env::Variables, read};
use anyhow::{Context, Result, bail, ensure};
use capsule_security as policy;
use policy::Policy;
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Compose {
    services: BTreeMap<String, Service>,
    version: Option<String>,
    name: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    depends_on: Option<Vec<String>>,
    build: Option<ContextSpec>,
    image: Option<String>,
    ports: Option<Vec<serde_json::Value>>,
    command: Option<serde_json::Value>,
    environment: Option<serde_json::Value>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum ContextSpec {
    Simple(String),
    Full(Build),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Build {
    context: String,
    dockerfile: Option<String>,
}

fn environment(vars: &mut Variables, k: &str, val: Option<&str>, source: &str) -> Result<()> {
    let key = policy::key(k)?;
    let v = vars.entry(key.clone()).or_default();
    v.sources.insert(source.into());
    if let Some(value) = val.filter(|s| !s.is_empty()) {
        ensure!(
            !policy::secret(&key) && !value.contains(['\n', '\0', '$']),
            Policy(format!(
                "inline secrets or substitution for {key}. Use --env-file"
            ))
        );
        if source != "Dockerfile ENV" {
            v.default = Some(value.into());
        }
    } else {
        v.required = true;
    }
    Ok(())
}

pub fn compose(plan: &mut Plan, raw: &str) -> Result<()> {
    ensure!(
        !raw.contains('$'),
        Policy("Compose interpolation. Supply explicit runtime values with --env-file".into())
    );
    let mut doc:Compose=serde_yaml_ng::from_str(raw).map_err(|e|{
        let line=e.location().map(|l|l.line()).unwrap_or_default();
        let cause=e.to_string();
        let field=cause.split("unknown field \x60").nth(1).and_then(|v|v.split('\x60').next()).filter(|v|policy::key(v).is_ok()).unwrap_or("invalid field or syntax");
        Policy(format!("Compose configuration at line {line} ({field}). Only one service with build or image, ports, command and environment is supported"))
    })?;
    if let Some(n) = doc.name {
        policy::name(&n)?;
    }
    if let Some(version) = doc.version {
        ensure!(
            version.starts_with(['2', '3']),
            "Unsupported Compose version"
        );
    }
    let mut aliases = Vec::new();
    if doc.services.len() > 1 {
        for (alias, s) in &doc.services {
            let Some((image, tag)) = s.image.as_deref().and_then(|i| i.split_once(':')) else {
                continue;
            };
            let Some(kind) = capsule_services::ALL
                .into_iter()
                .find(|k| k.provider().image == image)
            else {
                continue;
            };
            ensure!(s.ports.is_none()&&s.environment.is_none()&&s.command.is_none()&&s.build.is_none()&&s.depends_on.is_none()&&!plan.configured.iter().any(|v|v.kind==kind),Policy("Compose infrastructure overrides. Use one pinned image per service without ports, command or inline credentials".into()));
            let mut spec = capsule_services::Service::parse(
                &format!("{}:{}", kind.name(), tag.trim_end_matches("-alpine")),
                &plan.name,
            )?;
            spec.alias = Some(policy::name(alias)?);
            plan.configured.push(spec);
            aliases.push(alias.clone());
        }
        for name in &aliases {
            doc.services.remove(name);
        }
    }
    ensure!(
        doc.services.len() == 1,
        Policy("multi-service Compose. Use a single standalone service".into())
    );
    let (name, s) = doc.services.pop_first().context("Missing service")?;
    ensure!(
        s.depends_on.iter().flatten().all(|d| aliases.contains(d)),
        "Unknown Compose dependency"
    );
    plan.service = Some(policy::name(&name)?);
    if let Some(build) = s.build {
        let ctx = match build {
            ContextSpec::Simple(c) => c,
            ContextSpec::Full(b) => {
                ensure!(
                    b.dockerfile.as_deref().is_none_or(|v| v == "Dockerfile"),
                    Policy("a non-default Dockerfile".into())
                );
                b.context
            }
        };
        ensure!(
            matches!(ctx.as_str(), "." | "./"),
            Policy("a Compose build context outside the application".into())
        );
        ensure!(
            s.image.is_none(),
            Policy("simultaneous Compose image and build. Choose one".into())
        );
    } else {
        let image = s.image.context("A Compose service needs build or image")?;
        check_image(&image)?;
        plan.image = Some(image);
    }
    if let Some(ports) = s.ports {
        ensure!(
            ports.len() == 1,
            Policy("multiple ports. Publish one HTTP port".into())
        );
        let val = &ports[0];
        let raw = val
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| val.to_string());
        let parts: Vec<_> = raw.trim_end_matches("/tcp").split(':').collect();
        let (host, internal) = match parts.as_slice() {
            [p] => (None, *p),
            [h, p] | ["127.0.0.1", h, p] => (Some(policy::port(h)?), *p),
            _ => bail!(Policy("a non-loopback or unsupported port mapping".into())),
        };
        plan.internal_port = Some(policy::port(internal)?);
        plan.external_port = host;
    }
    if let Some(env) = s.environment {
        match env {
            serde_json::Value::Object(map) => {
                for (k, val) in map {
                    ensure!(
                        !val.is_array() && !val.is_object(),
                        "Compose environment must be scalar"
                    );
                    let s = val.to_string();
                    let v = if val.is_null() {
                        None
                    } else {
                        Some(val.as_str().unwrap_or(&s))
                    };
                    environment(&mut plan.environment, &k, v, "Compose")?;
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    let s = item
                        .as_str()
                        .context("Expected KEY=value in Compose environment")?;
                    let (k, v) = s.split_once('=').map_or((s, None), |(k, v)| (k, Some(v)));
                    ensure!(
                        !plan.environment.contains_key(k),
                        "Duplicate Compose variable"
                    );
                    environment(&mut plan.environment, k, v, "Compose")?;
                }
            }
            _ => bail!("Unsupported Compose environment syntax"),
        }
    }
    if let Some(cmd) = s.command {
        let raw = match cmd {
            serde_json::Value::String(s) => s,
            serde_json::Value::Array(args) => args
                .iter()
                .map(|v| {
                    v.as_str()
                        .filter(|v| !v.contains(' '))
                        .context("Use simple Compose command arguments")
                })
                .collect::<Result<Vec<_>>>()?
                .join(" "),
            _ => bail!("Unsupported Compose command"),
        };
        policy::argv(&raw)?;
        plan.start = Some(raw);
    }
    Ok(())
}

fn check_image(image: &str) -> Result<()> {
    ensure!(
        image.len() <= 255
            && image.starts_with(|c: char| c.is_ascii_alphanumeric())
            && image
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"./_:-@".contains(&b))
            && !image.contains("..")
            && image.split_once('@').is_none_or(|(_, digest)| digest
                .strip_prefix("sha256:")
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())))
            && !image.contains("//"),
        Policy("an unsupported image reference".into())
    );
    Ok(())
}

pub fn analyze(plan: &mut Plan, dir: &Path) -> Result<()> {
    if plan.image.is_some() {
        plan.confidence = 95;
        return Ok(());
    }
    let raw = read(dir, "Dockerfile")?
        .context("Compose build requires a Dockerfile at the project root")?;
    ensure!(
        !raw.contains(['\0', '\u{feff}']) && !raw.contains("\\\n") && !raw.contains("\\\r"),
        Policy(
            "a Dockerfile with escapes or line continuations. Use single-line instructions".into()
        )
    );
    for line in raw.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(comment) = line.strip_prefix('#') {
            let c = comment.trim_start().to_ascii_lowercase();
            ensure!(
                !c.starts_with("syntax") && !c.starts_with("escape") && !c.starts_with("check"),
                Policy("Dockerfile parser directives".into())
            );
            continue;
        }
        let (op, args) = line
            .split_once(char::is_whitespace)
            .context("Malformed Dockerfile instruction")?;
        let args = args.trim_start();
        let lower = args.to_ascii_lowercase();
        ensure!(
            !lower.contains("docker.sock")
                && !lower.contains("--network")
                && !lower.contains("--security")
                && !lower.contains("--mount")
                && !lower.contains("<<"),
            Policy("Dockerfile mounts, extra privileges, network overrides or heredocs".into())
        );
        match op.to_ascii_uppercase().as_str() {
            "FROM" => {
                let image = args
                    .split_whitespace()
                    .next()
                    .context("Missing base image")?;
                check_image(image)?;
                plan.bases.push(image.into());
            }
            "RUN" => {
                ensure!(!args.starts_with("--"), Policy("RUN flags".into()));
                plan.run_steps += 1;
            }
            "EXPOSE" => {
                if plan.internal_port.is_none() {
                    plan.internal_port = args
                        .split_whitespace()
                        .find_map(|s| policy::port(s.trim_end_matches("/tcp")).ok());
                }
            }
            "ENV" => {
                for pair in args.split_whitespace() {
                    let (k, v) = pair
                        .split_once('=')
                        .context("Use ENV KEY=value in Dockerfile")?;
                    environment(&mut plan.environment, k, Some(v), "Dockerfile ENV")?;
                }
            }
            "COPY" | "CMD" | "ENTRYPOINT" | "WORKDIR" | "USER" | "LABEL" | "STOPSIGNAL" => (),
            _ => bail!(Policy(format!(
                "an unsupported Dockerfile instruction ({})",
                policy::clean(op)
            ))),
        }
    }
    ensure!(!plan.bases.is_empty(), "Dockerfile has no FROM instruction");
    plan.confidence = 95;
    Ok(())
}

// The source directory here is always a private sanitized snapshot.
pub fn generate(plan: &Plan, dir: &Path) -> Result<String> {
    let port = plan
        .internal_port
        .context("Set start.port in capsule.yaml")?;
    let cmd = policy::argv(
        plan.start
            .as_deref()
            .context("Set start.command in capsule.yaml")?,
    )?;
    let mut body = String::new();
    let base = plan.base()?;
    let mut stage = String::new();
    if plan.language == "Node.js" {
        if plan.framework.as_deref() == Some("Next.js") {
            body.push_str("ENV NEXT_TELEMETRY_DISABLED=1\n");
        }
        if let Some(pm) = &plan.manager
            && pm != "npm"
        {
            body.push_str("RUN corepack enable\n");
            if let Some(pin) = &plan.manager_version {
                body.push_str(&format!("RUN corepack prepare {pm}@{pin} --activate\n"));
            }
        }
        for f in [
            "package.json",
            "package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
        ] {
            if dir.join(f).is_file() {
                body.push_str(&format!("COPY {f} ./\n"));
            }
        }
        stage =
            format!("FROM {base}\nWORKDIR /app\nCOPY --from=build --chown=1000:1000 /app /app\n");
        if plan.manager.as_deref() != Some("npm") {
            stage.push_str("COPY --from=build /usr/local/bin/ /usr/local/bin/\nCOPY --from=build /root/.cache/node/corepack/ /opt/corepack/\nENV COREPACK_HOME=/opt/corepack\n");
        }
    }
    let copy = "COPY --chown=1000:1000 . .\n";
    let late = plan.language == "Python" && plan.manager.as_deref() != Some("requirements");
    if late {
        body.push_str(copy);
    }
    if plan.manager.as_deref() == Some("requirements") {
        body.push_str("COPY requirements.txt ./\n");
    }
    if let Some(install) = &plan.install {
        body.push_str(&format!(
            "RUN {}\n",
            serde_json::to_string(&policy::argv(install)?)?
        ));
    }
    if !late {
        body.push_str(copy);
    }
    if let Some(build) = &plan.build {
        body.push_str(&format!(
            "RUN {}\n",
            serde_json::to_string(&policy::argv(build)?)?
        ));
    }
    Ok(format!(
        "FROM {base} AS build\nWORKDIR /app\n{body}{stage}ENV HOME=/tmp PORT={port} HOST=0.0.0.0\nUSER 1000:1000\nEXPOSE {port}\nCMD {}\n",
        serde_json::to_string(&cmd)?
    ))
}
