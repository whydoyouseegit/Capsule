use anyhow::{Context, Result, ensure};
use capsule_security as policy;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub services: BTreeMap<capsule_services::Kind, capsule_services::Settings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub healthcheck: Option<Health>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub migrations: Option<Commands>,
    pub version: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub runtime: Runtime,
    #[serde(default)]
    pub build: Build,
    #[serde(default)]
    pub start: Start,
    #[serde(default)]
    pub environment: BTreeMap<String, Rule>,
    #[serde(default)]
    pub resources: Resources,
}

#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Runtime {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_manager: Option<String>,
}
#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}
#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}
#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub generate: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}
#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Resources {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Health {
    pub path: String,
    #[serde(default = "timeout")]
    pub timeout: u64,
}
fn timeout() -> u64 {
    60
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Commands {
    pub command: String,
}
impl Config {
    pub fn parse(raw: &str) -> Result<Self> {
        let cfg:Self=serde_yaml_ng::from_str(raw).map_err(|e| {
            let at=e.location().map(|l|l.line()).unwrap_or_default();
            anyhow::anyhow!("Invalid capsule.yaml near line {at}. Check types and allowed fields against the schema")
        })?;
        ensure!(
            matches!(cfg.version, 1 | 2),
            "Supported capsule.yaml versions are 1 and 2"
        );
        if cfg.version == 2 {
            let tree: serde_json::Value = serde_yaml_ng::from_str(raw)
                .map_err(|_| anyhow::anyhow!("Check types in capsule.yaml"))?;
            serde_json::from_value::<Config>(tree).map_err(|_|anyhow::anyhow!("Invalid field type in capsule.yaml. Quote version strings and environment defaults"))?;
        }
        if cfg.version == 1 {
            ensure!(
                cfg.services.is_empty()
                    && cfg.healthcheck.is_none()
                    && cfg.migrations.is_none()
                    && cfg.environment.values().all(|v| v.from.is_none()),
                "Services, bindings, migrations and healthcheck require version 2"
            );
        }
        for (k, s) in &cfg.services {
            capsule_services::Service::new(*k, s, "app")?;
        }
        if let Some(h) = &cfg.healthcheck {
            ensure!(
                (1..=300).contains(&h.timeout)
                    && h.path.starts_with('/')
                    && !h.path.starts_with("//")
                    && h.path.len() < 512
                    && h.path
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"/_-.".contains(&c)),
                "Use a local healthcheck.path and a timeout of 1–300 seconds"
            );
        }
        if let Some(m) = &cfg.migrations {
            capsule_services::migrations::Migration::new("Custom", &m.command)?;
        }
        if let Some(n) = &cfg.name {
            policy::name(n)?;
        }
        if let Some(p) = cfg.start.port {
            policy::port(&p.to_string())?;
        }
        for cmd in [&cfg.start.command, &cfg.build.command, &cfg.build.install]
            .into_iter()
            .flatten()
        {
            policy::argv(cmd)?;
        }
        for (k, r) in &cfg.environment {
            policy::key(k)?;
            if let Some(from) = &r.from {
                ensure!(
                    !r.generate && r.default.is_none(),
                    "A service binding cannot have a default or generator"
                );
                let parts: Vec<_> = from.split('.').collect();
                ensure!(
                    parts.len() == 3
                        && parts[0] == "services"
                        && cfg.services.keys().any(|k| k.name() == parts[1])
                        && matches!(
                            parts[2],
                            "url" | "user" | "database" | "host" | "port" | "password"
                        ),
                    "Invalid service reference for {k}"
                );
            }
            ensure!(
                !r.generate || policy::can_generate(k),
                "Only local signing and session secrets can be generated"
            );
            ensure!(
                r.default.is_none() || !(r.secret || r.generate || policy::secret(k)),
                "Remove secret defaults from capsule.yaml. Provide values at runtime"
            );
            if let Some(v) = &r.default {
                ensure!(
                    !v.contains(['\n', '\r', '\0']),
                    "Invalid environment default"
                );
            }
        }
        Ok(cfg)
    }

    pub fn limits(&self, mem: Option<u64>, cpus: Option<f64>) -> Result<policy::Limits> {
        policy::Limits::new(
            mem.or(self
                .resources
                .memory
                .as_deref()
                .map(policy::memory)
                .transpose()
                .context("Invalid resources.memory")?),
            cpus.or(self.resources.cpu),
        )
    }
}
