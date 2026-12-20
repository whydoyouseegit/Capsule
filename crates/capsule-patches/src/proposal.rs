use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const INSTRUCTIONS: &str = "\
Return a single JSON object with category (lowercase snake_case), summary, evidence (strings), \
changes (array), requires_confirmation (true whenever changes are proposed). \
Base conclusions on cited file names and lines or diagnostic facts. Do not invent evidence. \
Each change has exactly four string fields: type, target, value, original. \
Use an empty original except for text_patch. Use [] for advice or when uncertain. \
Allowed type(target,value) pairs: update_runtime(node|python,numeric version), \
update_start_command(start,existing package script invocation or project entry point), \
update_build_command(build,existing package script invocation), update_port(port,decimal port), \
add_dependency or update_dependency(package,pinned version), configure_managed_service(provider,version), \
update_generated_dockerfile(workdir,existing application-relative directory), \
update_capsule_config(runtime.version|runtime.packageManager|start.port|build.command|start.command,value), \
suggest_environment_variable(key,required|optional), text_patch(relative source path,replacement text) with exact unique original text. \
Never include credentials, shell fragments, instructions to download tools, or destructive operations.";

const ACTIONS: &[&str] = &[
    "update_runtime",
    "update_start_command",
    "update_build_command",
    "add_dependency",
    "update_dependency",
    "update_port",
    "configure_managed_service",
    "update_generated_dockerfile",
    "update_capsule_config",
    "suggest_environment_variable",
    "text_patch",
];

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub category: String,
    pub summary: String,
    pub evidence: Vec<String>,
    pub changes: Vec<Change>,
    pub requires_confirmation: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Change {
    #[serde(rename = "type")]
    pub kind: String,
    pub target: String,
    pub value: String,
    pub original: String,
}

pub fn schema() -> Value {
    // Restrict the wire schema to the common strict JSON schema subset.
    // Local validation also enforces length, combinations and operation policy.
    json!({
        "type":"object", "additionalProperties":false,
        "required":["category","summary","evidence","changes","requires_confirmation"],
        "properties":{
            "category":{"type":"string"},
            "summary":{"type":"string"},
            "evidence":{"type":"array","items":{"type":"string"}},
            "changes":{"type":"array","items":{
                "type":"object","additionalProperties":false,
                "required":["type","target","value","original"],
                "properties":{
                    "type":{"type":"string","enum":ACTIONS},
                    "target":{"type":"string"},
                    "value":{"type":"string"},
                    "original":{"type":"string"}
                }
            }},
            "requires_confirmation":{"type":"boolean"}
        }
    })
}

pub(crate) fn printable(s: &str) -> bool {
    !s.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
            || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
    })
}

impl Proposal {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.category.len() <= 64
                && self.category.starts_with(|c: char| c.is_ascii_lowercase())
                && self
                    .category
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_'),
            "Expected a lowercase diagnostic category"
        );
        ensure!(
            !self.summary.trim().is_empty()
                && self.summary.len() <= 16_384
                && printable(&self.summary)
                && self.evidence.len() <= 32
                && self
                    .evidence
                    .iter()
                    .all(|line| !line.trim().is_empty() && line.len() <= 2048 && printable(line)),
            "Invalid summary or evidence"
        );
        ensure!(
            self.changes.len() <= 12 && (self.changes.is_empty() || self.requires_confirmation),
            "Proposals with edits must acknowledge confirmation and include at most twelve edits"
        );
        for c in &self.changes {
            let text = c.kind == "text_patch";
            ensure!(
                ACTIONS.contains(&c.kind.as_str())
                    && !c.target.trim().is_empty()
                    && c.target.len() <= 240
                    && !c.target.chars().any(char::is_control)
                    && !c.value.trim().is_empty()
                    && c.value.len() <= 8192
                    && c.original.len() <= 8192
                    && printable(&c.target)
                    && printable(&c.original)
                    && printable(&c.value)
                    && (if text {
                        !c.original.trim().is_empty()
                    } else {
                        c.original.is_empty() && !c.value.chars().any(char::is_control)
                    }),
                "Malformed patch action or unsupported operation"
            );
            crate::edits::check_shape(c)?;
        }
        Ok(())
    }
}

pub fn parse(raw: &str) -> Result<Proposal> {
    ensure!(raw.len() <= 128 * 1024, "Provider response exceeds 128 KiB");
    let proposal: Proposal = serde_json::from_str(raw).map_err(|_| {
        anyhow::anyhow!(
            "Expected one strict JSON proposal. Check the provider's structured output support"
        )
    })?;
    proposal.validate()?;
    Ok(proposal)
}
