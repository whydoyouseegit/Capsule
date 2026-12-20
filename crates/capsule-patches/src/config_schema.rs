//! Evaluate the JSON Schema vocabulary used by the bundled project schema.
//! Only the embedded document is compiled. Unknown assertions and references
//! fail compilation, including assertions below "if" or "not".
use anyhow::{Context, Result, bail, ensure};
use capsule_detect::config::Config;
use regex::Regex;
use serde_json::Value;
use std::{collections::BTreeMap, sync::LazyLock};

struct Schema {
    document: Value,
    patterns: BTreeMap<String, Regex>,
}

static BUNDLED: LazyLock<Result<Schema>> = LazyLock::new(|| {
    let document = serde_json::from_str(include_str!("../../../docs/capsule.schema.json"))?;
    let mut patterns = BTreeMap::new();
    compile(&document, &mut patterns)?;
    Ok(Schema { document, patterns })
});

fn compile(rule: &Value, patterns: &mut BTreeMap<String, Regex>) -> Result<()> {
    if rule.is_boolean() {
        return Ok(());
    }
    for (keyword, body) in rule.as_object().context("Expected a JSON Schema object")? {
        match keyword.as_str() {
            "properties" => {
                for sub in body
                    .as_object()
                    .context("Expected schema properties")?
                    .values()
                {
                    compile(sub, patterns)?;
                }
            }
            "additionalProperties" | "propertyNames" | "if" | "then" | "not" => {
                compile(body, patterns)?
            }
            "allOf" | "anyOf" => {
                for sub in body.as_array().context("Expected an array of schemas")? {
                    compile(sub, patterns)?;
                }
            }
            "pattern" => {
                let pattern = body.as_str().context("Expected a regular expression")?;
                // Express the bundled negative lookahead in Rust's regular subset.
                let supported = match pattern {
                    "^/(?!/)[A-Za-z0-9_/.-]*$" => "^/(?:[A-Za-z0-9_.-][A-Za-z0-9_/.-]*)?$",
                    other => other,
                };
                patterns.insert(pattern.into(), Regex::new(supported)?);
            }
            "$schema" | "title" | "description" | "default" | "type" | "const" | "enum"
            | "required" | "minLength" | "maxLength" | "minimum" | "maximum" => (),
            _ => bail!("Unsupported assertion in the bundled project schema"),
        }
    }
    Ok(())
}

impl Schema {
    fn accepts(&self, rule: &Value, x: &Value) -> bool {
        if let Some(b) = rule.as_bool() {
            return b;
        }
        if let Some(kind) = rule["type"].as_str() {
            let correct = match kind {
                "object" => x.is_object(),
                "boolean" => x.is_boolean(),
                "string" => x.is_string(),
                "integer" => x.is_i64() || x.is_u64(),
                "number" => x.is_number(),
                _ => false,
            };
            if !correct {
                return false;
            }
        }
        if rule.get("const").is_some_and(|v| v != x)
            || rule["enum"]
                .as_array()
                .is_some_and(|variants| !variants.contains(x))
            || rule["allOf"]
                .as_array()
                .is_some_and(|rules| !rules.iter().all(|r| self.accepts(r, x)))
            || rule["anyOf"]
                .as_array()
                .is_some_and(|rules| !rules.iter().any(|r| self.accepts(r, x)))
            || rule.get("not").is_some_and(|r| self.accepts(r, x))
            || (rule.get("if").is_some_and(|r| self.accepts(r, x))
                && rule.get("then").is_some_and(|r| !self.accepts(r, x)))
        {
            return false;
        }
        if let Some(obj) = x.as_object() {
            if rule["required"].as_array().is_some_and(|names| {
                names
                    .iter()
                    .any(|n| !n.as_str().is_some_and(|s| obj.contains_key(s)))
            }) {
                return false;
            }
            for (name, value) in obj {
                if rule
                    .get("propertyNames")
                    .is_some_and(|r| !self.accepts(r, &Value::String(name.clone())))
                {
                    return false;
                }
                let sub = rule["properties"]
                    .get(name)
                    .or_else(|| rule.get("additionalProperties"));
                if sub.is_some_and(|r| !self.accepts(r, value)) {
                    return false;
                }
            }
        }
        if let Some(s) = x.as_str() {
            let n = s.chars().count() as u64;
            if rule["minLength"].as_u64().is_some_and(|min| n < min)
                || rule["maxLength"].as_u64().is_some_and(|max| n > max)
                || rule["pattern"]
                    .as_str()
                    .is_some_and(|p| !self.patterns.get(p).is_some_and(|re| re.is_match(s)))
            {
                return false;
            }
        }
        if let Some(n) = x.as_f64() {
            return !rule["minimum"].as_f64().is_some_and(|min| n < min)
                && !rule["maximum"].as_f64().is_some_and(|max| n > max);
        }
        true
    }
}

/// Validate generated configurations against the local editor schema and
/// runtime policy. Configuration values never appear in validation errors.
pub fn validate_schema(yaml: &str) -> Result<()> {
    ensure!(
        yaml.len() <= 256 << 10,
        "Generated capsule.yaml exceeds 256 KiB"
    );
    let schema = BUNDLED
        .as_ref()
        .map_err(|_| anyhow::anyhow!("Cannot compile the bundled Capsule schema"))?;
    let value: Value = serde_yaml_ng::from_str(yaml)
        .map_err(|_| anyhow::anyhow!("Expected one YAML document with JSON-compatible values"))?;
    ensure!(
        schema.accepts(&schema.document, &value),
        "Generated capsule.yaml violates docs/capsule.schema.json. Check the version, field types and service bindings"
    );
    let config = Config::parse(yaml).map_err(|_| {
        anyhow::anyhow!("Generated capsule.yaml violates Capsule configuration policy")
    })?;
    config.limits(None, None)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn configuration_schema_and_policy_are_both_enforced() -> Result<()> {
        for good in [
            "version: 1\nname: simple",
            "version: 2\nhealthcheck: {path: /, timeout: 1}",
            "version: 2\nservices: {redis: {version: '7'}}\nenvironment: {REDIS_URL: {from: services.redis.url}}",
            "version: 2\nhealthcheck: {path: /api/health}\nresources: {cpu: 1.25, memory: 512M}",
        ] {
            validate_schema(good)?;
        }
        for bad in [
            "version: 1\nservices: {}", // ignored by the v1 compatibility parser
            "version: 2\nruntime: {language: unexpected}",
            "version: 2\nruntime: {version: 22}",
            "version: 2\nstart: {port: 0}",
            "version: 2\nruntime: {packageManager: command}",
            "version: 2\nservices: {postgres: {version: 'latest'}}",
            "version: 2\nhealthcheck: {path: '//evil'}",
            "version: 2\nenvironment: {API_KEY: {default: unsafe}}",
            "version: 2\nenvironment: {BAD: {secret: true, default: unsafe}}",
            "version: 2\nenvironment: {REDIS_URL: {from: services.redis.url}}",
            "version: 2\nresources: {memory: 1M}", // valid pattern but outside policy
            "version: 2\nprivileged: true",
        ] {
            assert!(validate_schema(bad).is_err(), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn schema_never_resolves_external_references() {
        let rule = serde_json::json!({"not":{"$ref":"https://example.invalid/schema"}});
        assert!(compile(&rule, &mut BTreeMap::new()).is_err());
    }
}
