use anyhow::{Result, ensure};
use capsule_detect::{Plan, config::Health, env::Values, languages::runtime_version};
use capsule_security as policy;

/// Per-launch choices. Never serialized or included in the repository cache.
#[derive(Default, Clone)]
pub struct Tuning {
    pub runtime: Option<String>,
    pub start: Option<String>,
    pub build: Option<String>,
    pub timeout: Option<u64>,
    pub values: Values,
    pub fingerprint: Option<String>,
    pub volatile: Vec<capsule_services::Kind>,
}
impl Tuning {
    pub(crate) fn apply(&self, p: &mut Plan, values: &mut Values) -> Result<()> {
        if self.runtime.is_some() || self.start.is_some() || self.build.is_some() {
            ensure!(
                matches!(p.language.as_str(), "Node.js" | "Python"),
                "Command overrides require a generated Node.js or Python build"
            );
            if let Some(raw) = &self.runtime {
                p.version = Some(runtime_version(raw, p.language == "Node.js")?)
            }
            if let Some(cmd) = &self.start {
                policy::argv(cmd)?;
                p.start = Some(cmd.clone());
                p.runnable = p.internal_port.is_some();
            }
            if let Some(cmd) = &self.build {
                policy::argv(cmd)?;
                p.build = Some(cmd.clone());
            }
        }
        if let Some(timeout) = self.timeout {
            ensure!(
                (1..=300).contains(&timeout),
                "Choose readiness timeout 1–300 seconds"
            );
            p.healthcheck
                .get_or_insert(Health {
                    path: "/".into(),
                    timeout,
                })
                .timeout = timeout;
        }
        for (k, v) in &self.values {
            policy::key(k)?;
            ensure!(
                !v.contains(['\n', '\r', '\0']),
                "Expected single-line environment values"
            );
            let var = p.environment.entry(k.clone()).or_default();
            var.sources.insert("Command Center".into());
            var.classify(k);
            values.insert(k.clone(), v.clone());
        }
        Ok(())
    }
}
