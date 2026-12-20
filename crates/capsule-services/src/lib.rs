pub mod detect;
pub mod migrations;
mod mongo;
mod mysql;
mod postgres;
mod redis;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Postgres,
    Mysql,
    Redis,
    Mongodb,
    Mariadb,
    Valkey,
}
pub const ALL: [Kind; 6] = [
    Kind::Postgres,
    Kind::Mysql,
    Kind::Redis,
    Kind::Mongodb,
    Kind::Mariadb,
    Kind::Valkey,
];

pub type Values = BTreeMap<String, String>;
pub struct Provider {
    pub name: &'static str,
    pub title: &'static str,
    pub port: u16,
    pub versions: &'static [&'static str],
    pub image: &'static str,
    pub suffix: &'static str,
    pub user: &'static str,
    pub volume: &'static str,
    pub connect: &'static str,
    pub probe: &'static str,
    pub init: Option<&'static str>,
    pub command: Option<&'static str>,
    pub env: fn(&str, &str, &str) -> Values,
}

impl Kind {
    pub fn provider(self) -> &'static Provider {
        match self {
            Self::Postgres => &postgres::PROVIDER,
            Self::Redis => &redis::REDIS,
            Self::Mysql => &mysql::MYSQL,
            Self::Mongodb => &mongo::PROVIDER,
            Self::Mariadb => &mysql::MARIA,
            Self::Valkey => &redis::VALKEY,
        }
    }
    pub fn name(self) -> &'static str {
        self.provider().name
    }
    pub fn cache(self) -> bool {
        matches!(self, Self::Redis | Self::Valkey)
    }
    pub fn sql(self) -> bool {
        !self.cache() && self != Self::Mongodb
    }
}
impl std::str::FromStr for Kind {
    type Err = anyhow::Error;
    fn from_str(raw: &str) -> Result<Self> {
        let s = match raw {
            "postgresql" => "postgres",
            "mongo" => "mongodb",
            s => s,
        };
        ALL.into_iter()
            .find(|k| k.name() == s)
            .context("Choose postgres, mysql, redis, mongodb, mariadb or valkey")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub persistent: Option<bool>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Service {
    pub kind: Kind,
    pub version: String,
    pub database: String,
    pub persistent: bool,
    pub alias: Option<String>,
}
impl Service {
    pub fn parse(raw: &str, app: &str) -> Result<Self> {
        let (name, version) = raw
            .split_once(':')
            .map_or((raw, None), |(n, v)| (n, Some(v.to_owned())));
        Self::new(
            name.parse()?,
            &Settings {
                version,
                ..Default::default()
            },
            app,
        )
    }
    pub fn new(kind: Kind, cfg: &Settings, app: &str) -> Result<Self> {
        let p = kind.provider();
        let version = cfg.version.as_deref().unwrap_or(p.versions[0]);
        ensure!(
            p.versions.contains(&version),
            "Unsupported {} version. Choose {}",
            p.title,
            p.versions.join(", ")
        );
        ensure!(
            !kind.cache() || cfg.database.is_none(),
            "Cache services use database index zero"
        );
        let mut database = cfg.database.clone().unwrap_or_else(|| {
            app.chars()
                .take(48)
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_lowercase()
                    } else {
                        '_'
                    }
                })
                .collect()
        });
        if kind.cache() {
            database = "0".into()
        } else {
            let reserved = matches!(
                database.to_ascii_lowercase().as_str(),
                "admin"
                    | "postgres"
                    | "mysql"
                    | "root"
                    | "template0"
                    | "template1"
                    | "local"
                    | "config"
                    | "information_schema"
                    | "performance_schema"
                    | "sys"
            );
            if cfg.database.is_none()
                && (reserved || !database.starts_with(|c: char| c.is_ascii_alphabetic()))
            {
                database.insert_str(0, "app_")
            }
            ensure!(
                (!reserved || cfg.database.is_none())
                    && database.len() <= 63
                    && database.starts_with(|c: char| c.is_ascii_alphabetic())
                    && database
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_'),
                "Choose a non-system database identifier using letters, digits and underscores"
            );
        }
        Ok(Self {
            kind,
            version: version.into(),
            database,
            persistent: cfg.persistent.unwrap_or(true),
            alias: None,
        })
    }
    pub fn image(&self) -> String {
        let p = self.kind.provider();
        format!("{}:{}{}", p.image, self.version, p.suffix)
    }
    pub fn fields(&self, password: &str) -> Values {
        let p = self.kind.provider();
        let host = p.name;
        let port = p.port;
        let db = &self.database;
        let user = if self.kind.cache() {
            "default"
        } else {
            "capsule_app"
        };
        let scheme = match self.kind {
            Kind::Postgres => "postgresql",
            Kind::Mysql | Kind::Mariadb => "mysql",
            Kind::Mongodb => "mongodb",
            _ => "redis",
        };
        let url = format!("{scheme}://{user}:{password}@{host}:{port}/{db}");
        Values::from([
            ("host".into(), host.into()),
            ("port".into(), port.to_string()),
            ("url".into(), url),
            ("user".into(), user.into()),
            ("password".into(), password.into()),
            ("database".into(), db.clone()),
        ])
    }
    pub fn bindings(&self) -> Values {
        let mut bindings = Values::new();
        let prefixes: &[&str] = match self.kind {
            Kind::Postgres => &["POSTGRES", "DB"],
            Kind::Mysql => &["MYSQL", "DB"],
            Kind::Mariadb => &["MARIADB", "MYSQL", "DB"],
            Kind::Redis => &["REDIS"],
            Kind::Valkey => &["VALKEY", "REDIS"],
            Kind::Mongodb => &["MONGO", "MONGODB"],
        };
        for prefix in prefixes {
            for (key, f) in [
                ("URL", "url"),
                ("HOST", "host"),
                ("PORT", "port"),
                ("USER", "user"),
                ("PASSWORD", "password"),
                ("DB", "database"),
                ("NAME", "database"),
                ("DATABASE", "database"),
            ] {
                bindings.insert(format!("{prefix}_{key}"), f.into());
            }
        }
        if self.kind.sql() {
            for k in ["DATABASE_URL", "DATABASE_DIRECT_URL", "DIRECT_URL"] {
                bindings.insert(k.into(), "url".into());
            }
        }
        if self.kind == Kind::Mongodb {
            for k in ["MONGO_URI", "MONGODB_URI", "DATABASE_URL"] {
                bindings.insert(k.into(), "url".into());
            }
        }
        bindings
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Managed {
    pub spec: Service,
    pub operation: String,
    pub container_id: String,
    pub volume: Option<String>,
    pub bindings: Values,
    #[serde(default)]
    pub initialized: bool,
}
impl Managed {
    pub fn handle(&self) -> String {
        format!("capsule-{}-{}", self.operation, self.spec.kind.name())
    }
    pub fn new(spec: Service, operation: String, bindings: Values) -> Self {
        let volume = spec
            .persistent
            .then(|| format!("capsule-{operation}-{}-data", spec.kind.name()));
        Self {
            spec,
            operation,
            container_id: String::new(),
            volume,
            bindings,
            initialized: false,
        }
    }
}
