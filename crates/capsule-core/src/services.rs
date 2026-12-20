use crate::{Interface, Mode, Request, store};
use anyhow::{Context, Result, ensure};
use capsule_detect::{
    Plan,
    env::{Values, Variables},
};
use capsule_services::{Kind, Managed, Service, detect::Confidence};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Default)]
pub struct Options {
    pub explicit: Vec<String>,
    pub auto: bool,
    pub disabled: bool,
    pub migrate: bool,
    pub no_migrations: bool,
}
impl Options {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !(self.disabled && (self.auto || !self.explicit.is_empty() || self.migrate))
                && !(self.migrate && self.no_migrations),
            "Incompatible service or migration options"
        );
        let mut names = std::collections::BTreeSet::new();
        for opt in &self.explicit {
            let s = Service::parse(opt, "app")?;
            ensure!(names.insert(s.kind), "Duplicate service {}", s.kind.name());
        }
        Ok(())
    }
}
pub struct Provision {
    pub service: Managed,
    pub env: Values,
    pub credentials: Values,
}

pub fn bind(
    spec: Service,
    vars: &mut Variables,
    values: &mut Values,
    launch: bool,
) -> Result<Provision> {
    let kind = spec.kind;
    let name = kind.name();
    let password = if launch {
        store::generate()
    } else {
        String::new()
    };
    let admin = if launch {
        store::generate()
    } else {
        String::new()
    };
    let fields = spec.fields(&password);
    let default = match kind {
        Kind::Postgres => "DATABASE_URL",
        Kind::Redis => "REDIS_URL",
        Kind::Mysql => "MYSQL_URL",
        Kind::Mongodb => "MONGODB_URI",
        Kind::Valkey => "VALKEY_URL",
        Kind::Mariadb => "MARIADB_URL",
    };
    let mut bindings = Values::new();
    let prefix = format!("services.{name}.");
    for (key, field) in spec.bindings() {
        if (key == default || vars.get(&key).is_some_and(|v| v.scope == "Runtime"))
            && vars.get(&key).is_none_or(|v| v.from.is_none())
        {
            bindings.insert(key, field);
        }
    }
    for (k, v) in vars.iter() {
        if let Some(field) = v.from.as_ref().and_then(|s| s.strip_prefix(&prefix)) {
            bindings.insert(k.clone(), field.into());
        }
    }
    for (k, f) in &bindings {
        ensure!(
            values.get(k).is_none_or(String::is_empty),
            "{k} conflicts with managed {name}. Remove the supplied value or choose --no-services"
        );
        let v = vars.entry(k.clone()).or_default();
        ensure!(
            v.scope.is_empty() || v.scope == "Runtime",
            "Managed credentials require a runtime variable"
        );
        v.sources
            .insert(format!("Managed {}", kind.provider().title));
        v.from = Some(format!("{prefix}{f}"));
        v.secret |= matches!(f.as_str(), "url" | "password");
        v.state = "Managed".into();
        v.classify(k);
        if launch {
            values.insert(
                k.clone(),
                fields.get(f).context("Invalid service mapping")?.clone(),
            );
        }
    }
    let env = (kind.provider().env)(&spec.database, &password, &admin);

    let credentials = Values::from([("app".into(), password), ("owner".into(), admin)]);
    Ok(Provision {
        service: Managed::new(spec, Uuid::new_v4().to_string(), bindings),
        env,
        credentials,
    })
}

pub fn plan(
    req: &Request,
    p: &mut Plan,
    values: &mut Values,
    ui: &dyn Interface,
) -> Result<Vec<Provision>> {
    let opt = &req.services;
    let launch = req.mode == Mode::Launch;
    if opt.disabled || !matches!(req.mode, Mode::Launch | Mode::DryRun) {
        return Ok(vec![]);
    }
    let mut selected: BTreeMap<_, _> = p.configured.iter().map(|s| (s.kind, s.clone())).collect();
    for raw in &opt.explicit {
        let mut spec = Service::parse(raw, &p.name)?;
        if let Some(s) = selected.get_mut(&spec.kind) {
            if raw.contains(':') {
                s.version = spec.version
            }
        } else {
            spec.alias = None;
            selected.insert(spec.kind, spec);
        }
    }
    let ambiguous = p
        .infrastructure
        .iter()
        .filter(|v| v.kind.is_some_and(|k| !k.cache()) && v.confidence >= Confidence::High)
        .count()
        > 1;
    for f in &p.infrastructure {
        if f.confidence == Confidence::Low || f.kind.is_some_and(|k| selected.contains_key(&k)) {
            continue;
        }
        let db = selected.keys().any(|k| !k.cache());
        if db && f.kind.is_none_or(|k| !k.cache()) {
            continue;
        }
        let existing = f.kind.map_or_else(
            || vec!["DATABASE_URL".to_owned()],
            |k| {
                Service::parse(k.name(), &p.name)
                    .map(|s| s.bindings().into_keys().collect())
                    .unwrap_or_default()
            },
        );
        if existing
            .iter()
            .any(|k| values.get(k).is_some_and(|v| !v.is_empty()))
        {
            continue;
        }
        let choice = if opt.auto
            && f.confidence >= Confidence::High
            && (!ambiguous || f.kind.is_some_and(Kind::cache))
        {
            f.kind
        } else if launch && (!opt.auto || ambiguous || f.kind.is_none()) {
            ui.service(f, &mut p.environment, values)?
        } else {
            None
        };
        if let Some(k) = choice {
            selected.insert(k, Service::parse(k.name(), &p.name)?);
        }
    }
    ensure!(
        selected.keys().filter(|k| !k.cache()).count() <= 1
            && selected.keys().filter(|k| k.cache()).count() <= 1,
        "Ambiguous bindings. Choose one database and one cache service"
    );
    let mut out = vec![];
    for mut s in selected.into_values() {
        if req.tuning.volatile.contains(&s.kind) {
            ensure!(
                !p.configured
                    .iter()
                    .any(|v| v.kind == s.kind && v.persistent),
                "Cannot override configured persistent storage"
            );
            s.persistent = false;
        }
        p.managed.push(s.clone());
        let provision = bind(s, &mut p.environment, values, launch)?;
        if let Some(driver) = &p.sql_driver
            && let Some(scheme) = driver.split_once('+').map(|v| v.0)
        {
            for (k, field) in &provision.service.bindings {
                if field == "url"
                    && let Some(url) = values.get_mut(k)
                    && url.starts_with(&format!("{scheme}://"))
                {
                    *url = url.replacen(scheme, driver, 1);
                }
            }
        }
        out.push(provision);
    }
    if opt.migrate {
        ensure!(
            p.migration.is_some() && p.managed.iter().any(|s| s.kind.sql()),
            "Migration needs a detected command and a managed SQL database"
        );
    }
    Ok(out)
}

pub fn update_states(vars: &mut Variables, values: &Values) {
    for (k, v) in vars {
        v.classify(k);
        if v.state == "Managed" {
            continue;
        }
        if values.get(k).is_none_or(String::is_empty) {
            v.state = "Missing".into()
        } else if v.state != "Generated" {
            v.state = "Provided".into()
        }
    }
}
pub fn forget_credentials(s: &Managed) -> Result<()> {
    store::erase(&s.operation, &["app".into(), "owner".into()])
}
