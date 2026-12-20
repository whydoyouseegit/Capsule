use crate::{Change, Proposal, proposal::printable};
use anyhow::{Context, Result, bail, ensure};
use capsule_context::Redactor;
use capsule_detect::{self as detect, config::Config};
use capsule_security as policy;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::Path};

mod config;
mod source;

pub(crate) struct Preview {
    pub files: Vec<String>,
    pub diff: String,
    pub automatic: bool,
}

fn safe_path(s: &str) -> Result<()> {
    policy::relative(Path::new(s))?;
    for component in s.split('/') {
        let lower = component.to_ascii_lowercase();
        let base = lower.split('.').next().unwrap_or("");
        ensure!(
            !component.is_empty()
                && !component.starts_with('.')
                && !component.ends_with('.')
                && !policy::excluded(component, false)
                && component
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                && !matches!(
                    base,
                    "con"
                        | "nul"
                        | "aux"
                        | "prn"
                        | "credentials"
                        | "secrets"
                        | "migrations"
                        | "vendor"
                        | "dist"
                        | "build"
                        | "data"
                )
                && !base
                    .starts_with("com")
                    .then(|| &base[3..])
                    .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit())
                && !base
                    .starts_with("lpt")
                    .then(|| &base[3..])
                    .is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit()),
            "Patch targets must be portable, visible application paths"
        );
    }
    Ok(())
}

pub(crate) fn check_shape(c: &Change) -> Result<()> {
    let t = c.target.as_str();
    let v = c.value.as_str();
    match (c.kind.as_str(), t) {
        ("update_port", "port") | ("update_capsule_config", "start.port") => {
            policy::port(v)?;
        }
        ("update_runtime", "node" | "python") | ("update_capsule_config", "runtime.version") => {
            ensure!(
                matches!(
                    v,
                    "20" | "22" | "24" | "26" | "3.10" | "3.11" | "3.12" | "3.13" | "3.14"
                ),
                "Choose a supported runtime version"
            );
            ensure!(
                t == "runtime.version" || (t == "node") == !v.contains('.'),
                "Runtime and version do not match"
            );
        }
        ("update_capsule_config", "runtime.packageManager") => {
            ensure!(
                matches!(v, "npm" | "pnpm" | "yarn" | "requirements" | "pip"),
                "Choose a supported package manager"
            );
        }
        ("update_start_command", "start")
        | ("update_build_command", "build")
        | ("update_capsule_config", "start.command" | "build.command") => {
            config::command(v)?;
        }
        ("suggest_environment_variable", _) => {
            policy::key(t)?;
            ensure!(
                matches!(v, "required" | "optional"),
                "Supply a requirement without any environment value"
            );
        }
        ("configure_managed_service", _) => {
            ensure!(
                matches!(
                    t,
                    "postgres" | "mysql" | "redis" | "mariadb" | "mongodb" | "valkey"
                ) && v.len() <= 12
                    && v.bytes().all(|b| b.is_ascii_digit() || b == b'.'),
                "Expected a known service and a numeric version"
            );
        }
        ("update_generated_dockerfile", "workdir") => {
            if v != "." {
                safe_path(v)?;
            }
        }
        ("add_dependency" | "update_dependency", _) => source::check_package(t, v)?,
        ("text_patch", _) => {
            safe_path(t)?;
            let ext = Path::new(t)
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("");
            ensure!(
                matches!(
                    ext,
                    "js" | "jsx"
                        | "mjs"
                        | "cjs"
                        | "ts"
                        | "tsx"
                        | "py"
                        | "rs"
                        | "go"
                        | "java"
                        | "cs"
                        | "html"
                        | "css"
                        | "vue"
                        | "svelte"
                        | "rb"
                        | "php"
                ),
                "Text edits are limited to application source. Use typed changes for configuration"
            );
        }
        _ => bail!("Unknown or mismatched patch target"),
    }
    Ok(())
}

fn read(root: &Path, path: &str) -> Result<Option<String>> {
    let path = root.join(path);
    if !path.try_exists()? {
        return Ok(None);
    }
    let metadata = fs::symlink_metadata(&path)?;
    ensure!(
        metadata.is_file() && !policy::is_link(&metadata) && metadata.len() <= 256 << 10,
        "Expected a regular patch target of at most 256 KiB"
    );
    Ok(Some(
        fs::read_to_string(path).context("Only UTF-8 files can be edited")?,
    ))
}

fn safe_text(text: &str, r: &Redactor) -> Result<()> {
    ensure!(
        printable(text)
            && !text.replace("\r\n", "\n").contains('\r')
            && r.redact(text).1 == 0
            && !text.contains("<redacted>"),
        "Patch contains sensitive or hidden content. Remove credentials and control characters before reviewing edits"
    );
    Ok(())
}

fn package(root: &Path) -> Result<Value> {
    let source = read(root, "package.json")?.context("This action requires package.json")?;
    let pkg: Value = serde_json::from_str(&source).context("Invalid package.json")?;
    ensure!(pkg.is_object(), "Expected an object in package.json");
    Ok(pkg)
}

fn plan(root: &Path) -> Result<detect::Plan> {
    let files = detect::files(root)?;
    let mut p = detect::detect(root, "app", &files, &Default::default())?;
    detect::analyze_env(&mut p, root, &files)?;
    Ok(p)
}

// Called only on an unpublished, link-free copy. All writes are discarded on
// any failure. Changes are replayed from typed actions, never by applying a diff.
pub(crate) fn prepare(root: &Path, p: &Proposal, r: &Redactor) -> Result<Preview> {
    safe_text(&p.category, r)?;
    safe_text(&p.summary, r)?;
    for line in &p.evidence {
        safe_text(line, r)?;
    }
    let mut before = BTreeMap::new();
    let mut automatic = true;
    for c in &p.changes {
        safe_text(&c.target, r)?;
        safe_text(&c.value, r)?;
        safe_text(&c.original, r)?;
        let (file, after, auto) = match c.kind.as_str() {
            "text_patch" => (&*c.target, source::replace(root, c)?, false),
            "add_dependency" | "update_dependency" => {
                let (file, text) = source::dependency(root, c)?;
                (file, text, false)
            }
            "update_generated_dockerfile" => {
                let (file, auto) = source::workdir(root, &c.value)?;
                ("Dockerfile", file, auto)
            }
            _ => {
                let (text, auto) = config::update(root, c)?;
                ("capsule.yaml", text, auto)
            }
        };
        let original = read(root, file)?;
        safe_text(original.as_deref().unwrap_or_default(), r)?;
        safe_text(&after, r)?;
        before.entry(file).or_insert(original);
        fs::write(root.join(file), after)?;
        automatic &= auto;
    }
    // Any new service reference, generated command or Dockerfile goes through
    // the same detector, config validator and Docker policy as a normal run.
    plan(root).context("Proposed tree fails Capsule validation")?;
    let mut diff = String::new();
    let mut files = Vec::new();
    for (name, old) in before {
        let new = read(root, name)?.context("Patch removed a file")?;
        if old.as_deref() != Some(&new) {
            crate::diff::append(&mut diff, name, old.as_deref(), &new);
            files.push(name.to_owned());
        }
    }
    ensure!(
        !files.is_empty() && diff.len() <= 256 << 10,
        "Empty patch or diff exceeds 256 KiB"
    );
    Ok(Preview {
        files,
        diff,
        automatic,
    })
}
