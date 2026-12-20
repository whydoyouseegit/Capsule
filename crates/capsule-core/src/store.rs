use crate::source::Origin;
use anyhow::{Context, Result, ensure};
use capsule_detect::env::{Values, Variables};
use capsule_runtime::{Deployment, Engine};
use directories::ProjectDirs;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Status {
    Created,
    Analyzing,
    Building,
    Starting,
    Running,
    Stopped,
    Failed,
    Removing,
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LaunchInfo {
    pub branch: Option<String>,
    pub manager: Option<String>,
    pub build: Option<String>,
    pub start: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Instance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<LaunchInfo>,
    pub name: String,
    pub origin: Origin,
    pub runtime: String,
    pub framework: Option<String>,
    pub config: Option<String>,
    pub deployment: Deployment,
    pub created_at: u64,
    pub started_at: Option<u64>,
    pub status: Status,
    pub environment: Variables,
    pub keys: Vec<String>,
    pub persisted: bool,
    pub url: String,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn root() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("CAPSULE_HOME") {
        let path = PathBuf::from(path);
        ensure!(path.is_absolute(), "CAPSULE_HOME must be absolute");
        return Ok(path);
    }
    Ok(ProjectDirs::from("io", "Capsule", "Capsule")
        .context("Cannot locate the user data directory. Set CAPSULE_HOME")?
        .data_local_dir()
        .to_owned())
}

/// Owns the advisory lock for one mutation of a named instance.
#[derive(Debug)]
pub struct InstanceLock(File);

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // A concurrent fork may keep a duplicate descriptor until exec. Release
        // the lock at the end of the operation even while that copy is open.
        let _ = fs2::FileExt::unlock(&self.0);
    }
}

pub struct Store {
    db: Connection,
    root: PathBuf,
}
impl Store {
    pub fn open() -> Result<Self> {
        Self::at(root()?)
    }
    pub fn at(root: PathBuf) -> Result<Self> {
        fs::create_dir_all(&root)?;
        let db = Connection::open(root.join("instances.sqlite3"))?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        let version: u64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        ensure!(
            version <= 2,
            "Newer Capsule database. Update Capsule to open it safely"
        );
        db.execute_batch("BEGIN IMMEDIATE;CREATE TABLE IF NOT EXISTS instances (name TEXT PRIMARY KEY COLLATE NOCASE,id TEXT NOT NULL UNIQUE, metadata TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS retained(volume TEXT PRIMARY KEY,instance TEXT NOT NULL,metadata TEXT NOT NULL);
 PRAGMA user_version=2; COMMIT;")?;
        Ok(Self { db, root })
    }
    pub fn lock(&self, name: &str) -> Result<InstanceLock> {
        capsule_security::name(name)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(
                self.root
                    .join(format!("op-{}.lock", name.to_ascii_lowercase())),
            )?;
        fs2::FileExt::try_lock_exclusive(&lock)
            .context("Another operation is in progress for this name. Retry after it completes")?;
        Ok(InstanceLock(lock))
    }
    pub fn available(&self, name: &str) -> Result<()> {
        ensure!(
            self.lookup(name)?.is_none(),
            "Instance {name} already exists. Use --name or capsule start {name}"
        );
        Ok(())
    }
    pub fn lookup(&self, name: &str) -> Result<Option<Instance>> {
        let record: Option<String> = self
            .db
            .query_row(
                "SELECT metadata FROM instances WHERE name=?1",
                [name],
                |r| r.get(0),
            )
            .optional()?;
        record
            .map(|r| serde_json::from_str(&r).context("Unreadable instance metadata"))
            .transpose()
    }
    pub fn get(&self, name: &str) -> Result<Instance> {
        capsule_security::name(name)?;
        self.lookup(name)?
            .with_context(|| format!("Instance {name} was not found. Run capsule list"))
    }
    pub fn all(&self) -> Result<Vec<Instance>> {
        let mut stmt = self
            .db
            .prepare("SELECT metadata FROM instances ORDER BY name")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }
    pub fn save(&self, instance: &Instance) -> Result<()> {
        let n = self.db.execute(
            "INSERT INTO instances(name,id,metadata) VALUES (?1,?2,?3)
        ON CONFLICT(name) DO UPDATE SET metadata=excluded.metadata WHERE instances.id=excluded.id",
            params![
                instance.name,
                instance.deployment.id,
                serde_json::to_string(instance)?
            ],
        )?;
        ensure!(n == 1, "Instance name is already in use");
        Ok(())
    }
    pub fn retain(&self, name: &str, s: &capsule_services::Managed) -> Result<()> {
        if let Some(volume) = &s.volume {
            self.db.execute(
                "INSERT OR REPLACE INTO retained VALUES (?1,?2,?3)",
                params![volume, name, serde_json::to_string(s)?],
            )?;
        }
        Ok(())
    }
    pub fn retained(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .db
            .prepare("SELECT volume FROM retained ORDER BY volume")?;
        Ok(stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn forget(&self, instance: &Instance) -> Result<()> {
        self.db.execute(
            "DELETE FROM instances WHERE id=?1",
            [&instance.deployment.id],
        )?;
        Ok(())
    }
    pub async fn sync(&self, engine: Option<&Engine>) -> Result<Vec<Instance>> {
        let mut list = self.all()?;
        for i in &mut list {
            let Some(engine) = engine else {
                i.status = Status::Unknown;
                continue;
            };
            let Ok(_lock) = self.lock(&i.name) else {
                // A concurrent replacement can stop the old pair before committing its new IDs.
                // Keep the writer's database state intact, but verify claims of liveness.
                if i.status == Status::Running
                    && !matches!(engine.running(&i.deployment).await, Ok(true))
                {
                    i.status = Status::Unknown;
                }
                continue;
            };
            let Some(current) = self.lookup(&i.name)? else {
                i.status = Status::Unknown;
                continue;
            };
            *i = current;
            let old = i.status;
            i.status = match engine.running(&i.deployment).await {
                Ok(true) => Status::Running,
                Ok(false) => Status::Stopped,
                Err(_) => Status::Failed,
            };
            if i.deployment.migration_status.as_deref() == Some("Running") {
                i.deployment.migration_status = Some("Interrupted".into());
                self.save(i)?;
            }
            if old != i.status {
                self.save(i)?;
            }
        }
        Ok(list)
    }
}

pub fn generate() -> String {
    let bytes: [u8; 32] = rand::random();
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn entry(op: &str, key: &str) -> Result<keyring::Entry> {
    keyring::Entry::new("Capsule", &format!("{op}.{key}"))
        .map_err(|_| anyhow::anyhow!("Cannot open the OS credential store"))
}

pub fn erase(op: &str, keys: &[String]) -> Result<()> {
    let mut failed = false;
    for key in keys {
        match entry(op, key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => (),
            Err(_) => failed = true,
        }
    }
    ensure!(
        !failed,
        "Could not remove all saved entries. Unlock the OS credential store and retry"
    );
    Ok(())
}

pub fn save_values(op: &str, values: &Values) -> Result<()> {
    let mut written = Vec::new();
    for (k, v) in values {
        let result = entry(op, k).and_then(|e| {
            e.set_password(v)
                .map_err(|_| anyhow::anyhow!("OS credential storage failed"))
        });
        if result.is_err() {
            erase(op, &written)?;
            anyhow::bail!(
                "Cannot store environment values. Unlock the credential store or use --temporary-env"
            );
        }
        written.push(k.clone());
    }
    Ok(())
}

pub fn probe() -> Result<()> {
    let op = uuid::Uuid::new_v4().to_string();
    let e = entry(&op, "probe")?;
    let value = generate();
    e.set_password(&value)?;
    let result = e.get_password();
    e.delete_credential()?;
    ensure!(result? == value, "Credential read failed");
    Ok(())
}

pub async fn load_values(i: &Instance, engine: &Engine) -> Result<Values> {
    if !i.persisted {
        return engine.values(&i.deployment, &i.keys).await;
    }
    saved_values(i)
}
pub fn saved_values(i: &Instance) -> Result<Values> {
    ensure!(i.persisted, "This instance has no persistent environment");
    let mut values = Values::new();
    for k in &i.keys {
        let value = entry(&i.deployment.operation, k)?
            .get_password()
            .map_err(|_| {
                anyhow::anyhow!("Saved value for {k} unavailable. Unlock the OS credential store")
            })?;
        values.insert(k.clone(), value);
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_descriptor_cannot_extend_an_operation_lock() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Store::at(dir.path().into())?;
        let guard = db.lock("preview")?;
        let duplicate = guard.0.try_clone()?;
        assert!(db.lock("Preview").is_err());
        drop(guard);
        let _next = db.lock("preview")?;
        drop(duplicate);
        assert!(db.lock("preview").is_err());
        Ok(())
    }
}
