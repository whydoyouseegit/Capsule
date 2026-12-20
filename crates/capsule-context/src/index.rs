use crate::{
    Redactor, clip,
    scan::{Candidate, Kind},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    path::Path,
};

// No source, question, path, log or per-token text is serialized. The index
// is a ranking hint only. The scanner rechecks eligibility on every request.
#[derive(Serialize, Deserialize, Default)]
struct Record {
    words: [u64; 32],
    imports: [u64; 16],
}
type Cache = BTreeMap<String, Record>;

fn hash(word: &str) -> usize {
    let mut hasher = DefaultHasher::new();
    word.hash(&mut hasher);
    hasher.finish() as usize
}
fn has(bits: &[u64], n: usize) -> bool {
    bits[(n >> 6) % bits.len()] & (1 << (n % 64)) != 0
}
fn mark(bits: &mut [u64], n: usize) {
    bits[(n >> 6) % bits.len()] |= 1 << (n % 64);
}
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|s| {
            (3..=72).contains(&s.len())
                && !matches!(
                    *s,
                    "the"
                        | "and"
                        | "why"
                        | "what"
                        | "how"
                        | "can"
                        | "from"
                        | "for"
                        | "this"
                        | "with"
                        | "are"
                        | "explain"
                        | "error"
                        | "project"
                        | "application"
                        | "import"
                        | "require"
                        | "true"
                        | "false"
                )
        })
}
fn build(text: &str) -> Record {
    let mut row = Record::default();
    for line in text.lines() {
        let line = line.to_ascii_lowercase();
        let line = line.trim_start();
        let import = [
            "import ", "from ", "use ", "mod ", "include ", "require ", "export ",
        ]
        .iter()
        .any(|prefix| line.starts_with(prefix))
            || line.contains("require(");
        for term in words(line) {
            let code = hash(term);
            mark(&mut row.words, code);
            if import {
                mark(&mut row.imports, code)
            }
        }
    }
    row
}

fn read_cache(path: &Path) -> Cache {
    if fs::symlink_metadata(path)
        .is_ok_and(|m| m.is_file() && m.len() < 6 * 1024 * 1024 && !capsule_security::is_link(&m))
        && let Ok(raw) = fs::read(path)
        && let Ok(cache) = serde_json::from_slice(&raw)
    {
        return cache;
    }
    Cache::new()
}
fn write_cache(dir: &Path, path: &Path, cache: &Cache) -> Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&tmp, cache)?;
    tmp.persist(path)?;
    Ok(())
}

fn base_rank(file: &Candidate) -> i32 {
    let depth = file.path.matches('/').count() as i32;
    let base = match file.kind {
        Kind::Manifest => 48,
        Kind::Config => 38,
        Kind::Lock => 32,
        Kind::Readme => 10,
        Kind::Source => {
            let name = file
                .path
                .rsplit('/')
                .next()
                .unwrap_or("")
                .split('.')
                .next()
                .unwrap_or("");
            if matches!(
                name,
                "main"
                    | "app"
                    | "index"
                    | "server"
                    | "lib"
                    | "manage"
                    | "run"
                    | "entrypoint"
                    | "wsgi"
                    | "asgi"
            ) {
                24
            } else {
                0
            }
        }
    };
    base - depth.min(8)
}

fn query_words(query: &str) -> BTreeSet<&str> {
    let (question, logs) = query.split_once('\n').unwrap_or((query, ""));
    let mut terms = words(question).take(32).collect::<BTreeSet<_>>();
    for line in logs.lines().rev() {
        terms.extend(words(line).take(10));
        if terms.len() >= 56 {
            break;
        }
    }
    terms
}

pub(crate) fn rank(
    files: Vec<Candidate>,
    query: &str,
    facts: &Value,
    cache_dir: &Path,
) -> Result<Vec<Candidate>> {
    let query = query.to_ascii_lowercase();
    let facts = facts.to_string().to_ascii_lowercase();
    let terms = query_words(&query);
    let path = cache_dir.join("context-v1.json");
    let can_cache = !cache_dir.as_os_str().is_empty()
        && !fs::symlink_metadata(cache_dir).is_ok_and(|m| capsule_security::is_link(&m));
    let mut cache = if can_cache {
        read_cache(&path)
    } else {
        Cache::new()
    };
    let mut current = Cache::new();
    let mut scores = Vec::new();
    let mut dirty = false;
    for file in files {
        let fingerprint = format!("{:x}", Sha256::digest(file.body.as_bytes()));
        let index = current.entry(fingerprint.clone()).or_insert_with(|| {
            cache.remove(&fingerprint).unwrap_or_else(|| {
                dirty = true;
                build(&file.body)
            })
        });
        let path = file.path.to_ascii_lowercase();
        let name = path.rsplit('/').next().unwrap_or(&path);
        let mut points = base_rank(&file);
        if query.contains(&path) || query.contains(name) {
            points += 180;
        }
        if facts.contains(&path) || facts.contains(name) {
            points += 30
        }
        if words(&path).any(|word| terms.contains(word)) {
            points += 46
        }
        points += terms
            .iter()
            .filter(|term| has(&index.words, hash(term)))
            .count()
            .min(12) as i32
            * 4;
        scores.push((points, fingerprint, file));
    }
    if can_cache && (dirty || !cache.is_empty()) {
        // An unwritable cache must not invalidate an otherwise safe prompt.
        let _ = write_cache(cache_dir, &path, &current);
    }
    scores.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));
    // Promote the immediate neighbours of entry points and stack frames.
    let imports: Vec<_> = scores
        .iter()
        .filter(|(p, _, f)| *p >= 16 && f.kind == Kind::Source)
        .take(4)
        .map(|(_, digest, _)| current[digest].imports)
        .collect();
    for (score, _, file) in &mut scores {
        let stem = file
            .path
            .rsplit('/')
            .next()
            .unwrap_or("")
            .split('.')
            .next()
            .unwrap_or("");
        if file.kind == Kind::Source
            && imports
                .iter()
                .any(|bits| has(bits, hash(&stem.to_ascii_lowercase())))
        {
            *score += 38;
        }
    }
    scores.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));
    Ok(scores
        .into_iter()
        .filter(|(score, ..)| *score > 0)
        .map(|(_, _, file)| file)
        .collect())
}

fn trace_lines(path: &str, query: &str) -> HashSet<usize> {
    let name = path.rsplit('/').next().unwrap_or(path);
    query
        .split(name)
        .skip(1)
        .filter_map(|suffix| {
            let suffix = suffix
                .strip_prefix(':')
                .or_else(|| suffix.strip_prefix("\", line "))?;
            suffix
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()
        })
        .collect()
}

impl Candidate {
    pub(crate) fn excerpt(&self, redactor: &Redactor, query: &str, limit: usize) -> Value {
        let mut snippet = json!({"path":self.path,"bytes":self.bytes});
        if self.kind == Kind::Lock {
            snippet["lockfile"] = json!(true);
            return snippet;
        }
        let query = query.to_ascii_lowercase();
        let traces = trace_lines(&self.path.to_ascii_lowercase(), &query);
        let terms = query_words(&query);
        let body = redactor.clean_lines(&self.body);
        let lines: Vec<&str> = body.lines().collect();
        let mut ranks = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let lower = line.to_ascii_lowercase();
            let hits = words(&lower)
                .filter(|word| terms.contains(word))
                .take(8)
                .count();
            let mut weight = hits * 12;
            if traces.contains(&(i + 1)) {
                weight += 500
            }
            if [
                "import ",
                "from ",
                "use ",
                "require(",
                "scripts",
                "dependencies",
                "engines",
                "listen(",
                "workdir ",
                "cmd ",
                "expose ",
            ]
            .iter()
            .any(|word| lower.contains(word))
            {
                weight += 3
            }
            ranks.push((weight, i));
        }
        ranks.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        let mut selected = BTreeMap::new();
        let mut remaining = limit.saturating_sub(snippet.to_string().len() + 12);
        for (weight, i) in ranks {
            if remaining < 14 || selected.len() >= 40 {
                break;
            }
            for offset in &[0isize, -1, 1, -2, 2][..if weight >= 12 { 5 } else { 1 }] {
                let Some(idx) = i.checked_add_signed(*offset) else {
                    continue;
                };
                let Some(line) = lines.get(idx) else { continue };
                let number = idx + 1;
                if line.trim().is_empty() || selected.contains_key(&number) {
                    continue;
                }
                let content = clip(line, remaining.saturating_sub(14).min(480));
                let cost = number.to_string().len() + 4 + json!(&content).to_string().len();
                if cost > remaining || selected.len() >= 40 {
                    break;
                }
                selected.insert(number, content);
                remaining -= cost;
            }
        }
        if selected.is_empty() {
            return Value::Null;
        }
        snippet["lines"] = json!(selected);
        snippet
    }
}
