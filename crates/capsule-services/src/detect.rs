use crate::{ALL, Kind};
use anyhow::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    Unknown,
    Low,
    Medium,
    High,
    Confirmed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Finding {
    pub kind: Option<Kind>,
    pub confidence: Confidence,
    pub evidence: BTreeSet<String>,
}
#[derive(Default)]
pub struct Scanner(BTreeMap<Option<Kind>, Finding>);
pub fn scope(file: &str) -> &'static str {
    if file.split('/').any(|s| {
        matches!(
            s,
            "test"
                | "tests"
                | "spec"
                | "specs"
                | "__tests__"
                | "fixtures"
                | "test-sites"
                | "examples"
                | "example"
                | "e2e"
        ) || s.contains(".spec.")
            || s.contains(".test.")
            || s.starts_with("test_")
            || s.ends_with("_test.go")
            || s.ends_with("_test.py")
            || s.ends_with("_spec.rb")
            || s.starts_with("vitest.")
            || s.starts_with("playwright.")
    }) {
        "Test"
    } else if file.contains(".config.") || file.starts_with("scripts/") {
        "Development"
    } else {
        "Runtime"
    }
}
impl Scanner {
    pub fn add(&mut self, kind: Option<Kind>, confidence: Confidence, file: &str, reason: &str) {
        let f = self.0.entry(kind).or_insert_with(|| Finding {
            kind,
            confidence,
            evidence: BTreeSet::new(),
        });
        f.confidence = f.confidence.max(confidence);
        if f.evidence.len() < 24 {
            f.evidence
                .insert(format!("{} → {reason}", capsule_security::clean(file)));
        }
    }
    pub fn scan(
        &mut self,
        files: &[String],
        read: impl Fn(&str) -> Result<Option<String>>,
    ) -> Result<()> {
        use Confidence::*;
        use Kind::*;
        let groups = [
            (
                Postgres,
                &[
                    "pg",
                    "postgres",
                    "psycopg",
                    "psycopg2",
                    "psycopg2-binary",
                    "asyncpg",
                    "tokio-postgres",
                    "pgx",
                    "postgresql",
                    "pdo_pgsql",
                ][..],
            ),
            (
                Redis,
                &[
                    "redis",
                    "ioredis",
                    "redis-py",
                    "go-redis",
                    "ext-redis",
                    "predis",
                ],
            ),
            (
                Mysql,
                &[
                    "mysql",
                    "mysql2",
                    "pymysql",
                    "mysqlclient",
                    "mysql-connector-python",
                    "pdo_mysql",
                ],
            ),
            (
                Mongodb,
                &["mongodb", "mongoose", "pymongo", "motor", "ext-mongodb"],
            ),
            (Mariadb, &["mariadb"]),
            (Valkey, &["valkey", "iovalkey", "valkey-go"]),
        ];
        let tokens = Regex::new(r"[a-z0-9_-]+")?;
        let dialect = Regex::new(
            r#"(?i)(?:provider|dialect|type|engine|client)['"]?\s*[:=]\s*['"](?:django\.db\.backends\.)?(postgresql|postgres|mysql2?|mongodb|mariadb|pg)['"]"#,
        )?;
        let import = Regex::new(
            r#"(?im)(?:\bfrom\s+|\bimport\s+|require\s*\(\s*|import\s*\(\s*|use\s+|://[^ \n]*?/)(?:['"])?([a-z0-9_-]+)"#,
        )?;
        let scheme =
            Regex::new(r"(?i)\b(postgres(?:ql)?|mysql|redis|mariadb|mongodb|valkey)(?:\+\w+)?://")?;
        for path in files {
            if scope(path) == "Test" || path.starts_with('.') && !path.starts_with(".env.") {
                continue;
            }
            let manifest = matches!(
                path.as_str(),
                "Cargo.toml"
                    | "go.mod"
                    | "Gemfile"
                    | "requirements.txt"
                    | "pyproject.toml"
                    | "Pipfile"
            );
            let code = path.rsplit_once('.').is_some_and(|(_, e)| {
                matches!(
                    e,
                    "ts" | "js"
                        | "cjs"
                        | "mjs"
                        | "tsx"
                        | "jsx"
                        | "py"
                        | "rs"
                        | "go"
                        | "php"
                        | "rb"
                        | "prisma"
                )
            });
            if !(manifest
                || code
                || matches!(
                    path.as_str(),
                    "package.json"
                        | "composer.json"
                        | ".env.example"
                        | ".env.template"
                        | ".env.sample"
                ))
            {
                continue;
            }
            let Some(data) = read(path)? else { continue };
            if matches!(path.as_str(), "package.json" | "composer.json") {
                if let Ok(pkg) = serde_json::from_str::<serde_json::Value>(&data) {
                    for (field, level) in [
                        ("dependencies", High),
                        ("require", High),
                        ("optionalDependencies", Medium),
                        ("devDependencies", Low),
                        ("require-dev", Low),
                    ] {
                        if let Some(deps) = pkg[field].as_object() {
                            for key in deps.keys() {
                                let key = key.rsplit('/').next().unwrap_or(key);
                                for (kind, names) in groups {
                                    if names.contains(&key) {
                                        self.add(
                                            Some(kind),
                                            level,
                                            path,
                                            &format!("{field} / {key}"),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                continue;
            }
            if manifest {
                let mut level = High;
                for line in data.lines() {
                    let line = line
                        .split('#')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_ascii_lowercase();
                    if line.starts_with('[') || line.starts_with("group ") {
                        level = if line.contains("dev")
                            || line.contains("test")
                            || line.contains("build-dependencies")
                            || line.contains("optional")
                            || line.contains("dependency-groups")
                        {
                            Low
                        } else {
                            High
                        };
                        continue;
                    }
                    if line == "end" {
                        level = High;
                    }
                    if line.starts_with("//") {
                        continue;
                    }
                    for t in tokens.find_iter(&line) {
                        for (kind, names) in groups {
                            if names.contains(&t.as_str()) {
                                self.add(Some(kind), level, path, t.as_str());
                            }
                        }
                    }
                }
                continue;
            }
            for c in dialect
                .captures_iter(&data)
                .chain(scheme.captures_iter(&data))
            {
                let s = c[1].to_ascii_lowercase();
                let s = match s.as_str() {
                    "pg" => "postgres",
                    "mysql2" => "mysql",
                    v => v,
                };
                if let Ok(k) = s.parse() {
                    self.add(
                        Some(k),
                        if code { Confirmed } else { Medium },
                        path,
                        "database dialect or URI",
                    );
                }
            }
            if code {
                for c in import.captures_iter(&data) {
                    for (kind, names) in groups {
                        if names.contains(&&c[1]) {
                            self.add(
                                Some(kind),
                                if scope(path) == "Development" {
                                    Low
                                } else {
                                    High
                                },
                                path,
                                &format!("{} client", kind.provider().title),
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }
    pub fn finish(mut self, variables: impl Iterator<Item = String>) -> Vec<Finding> {
        use Confidence::*;
        for key in variables {
            let generic = matches!(
                key.as_str(),
                "DATABASE_URL" | "DATABASE_DIRECT_URL" | "DIRECT_URL"
            ) || key.starts_with("DB_");
            if generic {
                let known: Vec<_> = self
                    .0
                    .values()
                    .filter(|v| v.confidence >= Medium)
                    .filter_map(|v| v.kind.filter(|k| !k.cache()))
                    .collect();
                if known.len() == 1 {
                    self.add(Some(known[0]), Medium, "environment", &key)
                } else {
                    self.add(None, Unknown, "environment", &key)
                }
            } else {
                for k in ALL {
                    if key.starts_with(&format!("{}_", k.name().to_ascii_uppercase()))
                        || (key == "MONGO_URI" && k == Kind::Mongodb)
                    {
                        self.add(Some(k), Medium, "environment", &key)
                    }
                }
            }
        }
        if self
            .0
            .values()
            .filter(|v| v.kind.is_some_and(|k| !k.cache()) && v.confidence >= Medium)
            .count()
            == 1
            && let Some(e) = self.0.remove(&None)
            && let Some(f) = self
                .0
                .values_mut()
                .find(|f| f.kind.is_some_and(|k| !k.cache()) && f.confidence >= Medium)
        {
            f.evidence.extend(e.evidence);
        }
        self.0.into_values().collect()
    }
}
