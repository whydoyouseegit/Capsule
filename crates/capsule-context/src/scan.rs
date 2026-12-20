use anyhow::{Context, Result, bail, ensure};
use capsule_security as policy;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::{fs, io::Read, path::Path};

const MAX_FILE: u64 = 128 * 1024;
const MAX_INPUT: u64 = 24 * 1024 * 1024;
const MAX_FILES: usize = 4096;
const MAX_ENTRIES: usize = 30_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Source,
    Manifest,
    Config,
    Lock,
    Readme,
}

pub(crate) struct Candidate {
    pub path: String,
    pub kind: Kind,
    pub bytes: u64,
    pub body: String,
}

fn forbidden(name: &str) -> bool {
    name.starts_with(".env")
        || policy::excluded(name, false)
        || [
            "credential",
            "private_key",
            "private-key",
            "service-account",
            "service_account",
            "secret.",
            "secrets.",
            "auth.json",
        ]
        .iter()
        .any(|needle| name.contains(needle))
        || matches!(
            name,
            "target"
                | "dist"
                | "build"
                | "vendor"
                | "deps"
                | "coverage"
                | "data"
                | "appdata"
                | "app-data"
                | "uploads"
                | "storage"
                | "backups"
                | "backup"
                | "dumps"
                | "volumes"
                | "docker-volumes"
                | "pgdata"
                | "mysql-data"
                | "tmp"
                | "cache"
                | "logs"
                | "sessions"
                | "cookies"
                | "tokens"
                | "keys"
                | "id_dsa"
                | "certs"
                | "database-dumps"
        )
        || name.starts_with('.') && !matches!(name, ".nvmrc" | ".node-version" | ".python-version")
        || name.ends_with(".min.js")
        || name.ends_with(".min.css")
        || name.ends_with(".lock.json") && name != "packages.lock.json"
}

fn classify(name: &str) -> Option<Kind> {
    Some(match name {
        "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "cargo.lock" | "go.sum"
        | "poetry.lock" | "uv.lock" | "pipfile.lock" | "gemfile.lock" | "composer.lock"
        | "packages.lock.json" | "bun.lock" => Kind::Lock,
        "package.json" | "requirements.txt" | "pyproject.toml" | "pipfile" | "cargo.toml"
        | "go.mod" | "gemfile" | "pom.xml" | "composer.json" | "build.gradle" | "setup.cfg" => {
            Kind::Manifest
        }
        "dockerfile"
        | "capsule.yaml"
        | "compose.yaml"
        | "compose.yml"
        | "docker-compose.yml"
        | "docker-compose.yaml"
        | ".nvmrc"
        | ".node-version"
        | ".python-version"
        | "procfile"
        | "tsconfig.json"
        | "pnpm-workspace.yaml"
        | "schema.prisma" => Kind::Config,
        "readme.md" | "readme.rst" | "readme" => Kind::Readme,
        _ if name.contains(".config.") || name.starts_with("dockerfile.") => {
            match name.rsplit('.').next()? {
                "ts" | "js" | "cjs" | "mjs" | "json" | "yaml" | "yml" | "toml" | "dev" | "prod"
                | "development" | "production" => Kind::Config,
                _ => return None,
            }
        }
        _ => match name.rsplit_once('.')?.1 {
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "py" | "rs" | "go"
            | "java" | "kt" | "scala" | "php" | "rb" | "cs" | "fs" | "csproj" | "swift" | "c"
            | "cc" | "cpp" | "h" | "hpp" | "lua" | "ex" | "exs" | "dart" | "vue" | "svelte"
            | "astro" | "html" | "css" | "prisma" | "graphql" => Kind::Source,
            _ => return None,
        },
    })
}

// Never let a project-local ignore file read paths outside the snapshot.
// In particular, do not consult global or ancestor Git configuration.
fn read_text(root: &Path, path: &Path, meta: &fs::Metadata, limit: u64) -> Result<Option<String>> {
    if !meta.is_file() || meta.len() > limit || policy::is_link(meta) {
        return Ok(None);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Ok(None);
        }
    }
    let canonical = path.canonicalize()?;
    ensure!(
        canonical.starts_with(root),
        "AI context path escapes the snapshot"
    );
    let mut bytes = Vec::new();
    fs::File::open(canonical)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit || bytes.contains(&0) {
        return Ok(None);
    }
    Ok(String::from_utf8(bytes).ok().filter(|s| {
        !s.chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    }))
}

fn rules(root: &Path, dir: &Path, name: &str) -> Result<Option<Gitignore>> {
    let path = dir.join(name);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => bail!("Cannot verify an AI context ignore file"),
    };
    let raw = read_text(root, &path, &meta, 64 * 1024)?
        .context("An ignore file must be regular UTF-8 text up to 64 KiB")?;
    let mut builder = GitignoreBuilder::new(dir);
    builder.case_insensitive(cfg!(windows))?;
    for line in raw.trim_start_matches('\u{feff}').lines() {
        builder.add_line(None, line).map_err(|_| {
            anyhow::anyhow!("Invalid rule in {name}, review the project's AI context exclusions")
        })?;
    }
    Ok(Some(builder.build().map_err(|_| {
        anyhow::anyhow!("Could not compile {name} exclusions")
    })?))
}

fn ignored(path: &Path, is_dir: bool, rules: &[Gitignore]) -> bool {
    rules
        .iter()
        .rev()
        .map(|ig| ig.matched(path, is_dir))
        .find(|m| !m.is_none())
        .is_some_and(|m| m.is_ignore())
}

struct Scanner<'a> {
    root: &'a Path,
    cache: &'a Path,
    git: Vec<Gitignore>,
    capsule: Vec<Gitignore>,
    remaining: usize,
    bytes: u64,
    files: Vec<Candidate>,
}
impl Scanner<'_> {
    fn walk(&mut self, dir: &Path, depth: usize) -> Result<()> {
        ensure!(
            depth <= 48,
            "AI context nesting exceeds 48 directories. Select a smaller project"
        );
        let (git, capsule) = (self.git.len(), self.capsule.len());
        self.git.extend(rules(self.root, dir, ".gitignore")?);
        self.capsule
            .extend(rules(self.root, dir, ".capsuleignore")?);
        let mut entries = fs::read_dir(dir)?
            .take(self.remaining + 1)
            .collect::<std::io::Result<Vec<_>>>()?;
        ensure!(
            entries.len() <= self.remaining,
            "AI index exceeds 30,000 directory entries. Select a smaller source"
        );
        self.remaining -= entries.len();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            if self.files.len() >= MAX_FILES {
                break;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();
            if forbidden(&lower) || policy::clean(&name) != name || name.contains(['\\', ':']) {
                continue;
            }
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            if policy::is_link(&meta)
                || path == self.cache
                || ignored(&path, meta.is_dir(), &self.git)
                || ignored(&path, meta.is_dir(), &self.capsule)
            {
                continue;
            }
            if meta.is_dir() {
                self.walk(&path, depth + 1)?;
                continue;
            }
            let Some(kind) = classify(&lower) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let body = if kind == Kind::Lock {
                String::new()
            } else {
                if self.bytes.saturating_add(meta.len()) > MAX_INPUT {
                    continue;
                }
                let Some(s) = read_text(self.root, &path, &meta, MAX_FILE)? else {
                    continue;
                };
                self.bytes += s.len() as u64;
                s
            };
            self.files.push(Candidate {
                path: path
                    .strip_prefix(self.root)?
                    .to_string_lossy()
                    .replace('\\', "/"),
                kind,
                bytes: meta.len(),
                body,
            });
        }
        self.git.truncate(git);
        self.capsule.truncate(capsule);
        Ok(())
    }
}

pub(crate) fn candidates(root: &Path, cache: &Path) -> Result<Vec<Candidate>> {
    let meta = fs::symlink_metadata(root)?;
    ensure!(
        meta.is_dir() && !policy::is_link(&meta),
        "AI context requires a regular workspace directory"
    );
    let root = root.canonicalize()?;
    let cache = cache.canonicalize().unwrap_or_else(|_| cache.to_owned());
    let mut scanner = Scanner {
        root: &root,
        cache: &cache,
        git: vec![],
        capsule: vec![],
        remaining: MAX_ENTRIES,
        bytes: 0,
        files: vec![],
    };
    scanner.walk(&root, 0)?;
    Ok(scanner.files)
}
