use anyhow::Result;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};
pub fn fingerprint(dir: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    for f in capsule_detect::files(dir)? {
        let data = fs::read(dir.join(&f))?;
        hash.update((f.len() as u64).to_le_bytes());
        hash.update(f.as_bytes());
        hash.update((data.len() as u64).to_le_bytes());
        hash.update(data);
    }
    Ok(format!("{:x}", hash.finalize()))
}

use crate::{
    Request,
    source::{self, Origin, Snapshot, Source, copy_tree},
    store::{now, root},
};
use anyhow::{Context, ensure};
use capsule_detect::Plan;
use capsule_security as policy;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::time::{sleep, timeout};

const ENGINE: &str = concat!(env!("CARGO_PKG_VERSION"), "-3");
const MAX: u64 = 1024 << 20;
/// A user preference can lower the automatic pruning ceiling.
pub fn limit_mib() -> u64 {
    let read = || -> Result<u64> {
        let path = store_limit_path()?;
        let meta = fs::symlink_metadata(&path)?;
        ensure!(
            meta.is_file() && !policy::is_link(&meta) && meta.len() < 16,
            "Invalid cache limit"
        );
        Ok(fs::read_to_string(path)?.trim().parse()?)
    };
    read()
        .ok()
        .filter(|v| (64..=1024).contains(v))
        .unwrap_or(MAX >> 20)
}
fn store_limit_path() -> Result<PathBuf> {
    Ok(root()?.join("cache-mib"))
}
pub fn set_limit_mib(limit: u64) -> Result<()> {
    ensure!(
        (64..=1024).contains(&limit),
        "Choose a cache limit between 64 and 1024 MiB"
    );
    let dir = root()?;
    fs::create_dir_all(&dir)?;
    let tmp = tempfile::NamedTempFile::new_in(&dir)?;
    fs::write(tmp.path(), limit.to_string())?;
    tmp.persist(store_limit_path()?)?;
    Ok(())
}
const TTL: u64 = 30 * 24 * 3600;
fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn directory() -> Result<PathBuf> {
    let dir = root()?.join("cache-v2");
    fs::create_dir_all(&dir)?;
    ensure!(
        !policy::is_link(&fs::symlink_metadata(&dir)?),
        "Linked cache directory refused"
    );
    Ok(dir)
}
fn lock(dir: &Path) -> Result<fs::File> {
    let f = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("index.lock"))?;
    fs2::FileExt::lock_exclusive(&f)?;
    Ok(f)
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub repository: String,
    pub branch: String,
    pub commit: String,
    pub timestamp: u64,
    pub updated: u64,
    pub fingerprint: String,
    pub engine: String,
    #[serde(default)]
    head_observed_ns: u64,
}
#[derive(Default, Serialize)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    pub analyses: u64,
    pub bytes: u64,
    pub removed: u64,
    pub corrupt: u64,
}
fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("Cache path")?)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}
fn metadata(path: &Path) -> Result<Entry> {
    let e: Entry = serde_json::from_slice(&fs::read(path.join("meta.json"))?)?;
    ensure!(
        // A detector upgrade invalidates the plan key, not immutable source bytes.
        source::sha(&e.commit)?.len() == 40 && e.fingerprint == fingerprint(&path.join("tree"))?,
        "Corrupt source cache"
    );
    Ok(e)
}
fn valid(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn checked_plan(path: &Path) -> Result<Plan> {
    let bytes = fs::read(path)?;
    ensure!(
        bytes.len() >= 64 && digest(&bytes[64..]).as_bytes() == &bytes[..64],
        "Corrupt analysis cache"
    );
    Ok(serde_json::from_slice(&bytes[64..])?)
}
pub fn catalog(clean: bool, prune: bool) -> Result<Catalog> {
    let dir = directory()?;
    let _guard = lock(&dir)?;
    maintain(&dir, clean, prune, true)
}
fn maintain(dir: &Path, clean: bool, prune: bool, check: bool) -> Result<Catalog> {
    let max = limit_mib() << 20;
    let mut rows = vec![];
    let mut result = Catalog::default();
    for item in fs::read_dir(dir)? {
        let item = item?;
        let path = item.path();
        let name = item.file_name();
        let n = name.to_string_lossy();
        let meta = fs::symlink_metadata(&path)?;
        if policy::is_link(&meta) {
            result.corrupt += 1;
            continue;
        }
        let plan = n.strip_prefix("plan-").is_some_and(|s| valid(s, 64)) && meta.is_file();
        let repo = n.strip_prefix("repo-").is_some_and(|s| valid(s, 104)) && meta.is_dir();
        if !plan && !repo {
            continue;
        }
        let entry: Option<Entry> = if repo {
            if check {
                metadata(&path).ok()
            } else {
                fs::read(path.join("meta.json"))
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
            }
        } else {
            None
        };
        let bad = if repo {
            entry.is_none()
        } else {
            check && checked_plan(&path).is_err()
        };
        if bad {
            result.corrupt += 1;
        }
        let size = if repo {
            capsule_detect::files(&path)?
                .iter()
                .map(|p| fs::metadata(path.join(p)).map(|m| m.len()))
                .sum::<std::io::Result<u64>>()?
        } else {
            meta.len()
        };
        let accessed = entry.as_ref().map_or_else(
            || {
                meta.modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |t| t.as_secs())
            },
            |e| e.updated,
        );
        rows.push((accessed, size, path, entry, bad));
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    for (accessed, size, path, entry, bad) in rows {
        if clean
            || prune && (bad || now().saturating_sub(accessed) > TTL || result.bytes + size > max)
        {
            if path.is_dir() {
                fs::remove_dir_all(path)?
            } else {
                fs::remove_file(path)?
            }
            result.removed += 1;
        } else {
            result.bytes += size;
            if let Some(e) = entry {
                result.entries.push(e);
            } else if !bad {
                result.analyses += 1;
            }
        }
    }
    Ok(result)
}
pub fn plan_key(s: &Snapshot, r: &Request) -> Result<String> {
    let data = serde_json::to_vec(&(
        ENGINE,
        &s.fallback,
        &s.origin.path,
        &r.overrides,
        if s.origin.repository_url.is_some() {
            format!("{:?}:{:?}", s.origin.repository_url, s.origin.commit)
        } else {
            fingerprint(&s.root)?
        },
    ))?;
    Ok(format!("plan-{}", digest(data)))
}
pub fn get_plan(key: &str) -> Option<Plan> {
    let dir = directory().ok()?;
    let _guard = lock(&dir).ok()?;
    let path = dir.join(key);
    if policy::is_link(&fs::symlink_metadata(&path).ok()?) {
        return None;
    }
    checked_plan(&path).ok()
}
pub fn save_plan(key: &str, plan: &Plan) -> Result<()> {
    // Values are deliberately skipped by serde. Keep plans with defaults out of the cache.
    if plan.environment.values().any(|v| v.default.is_some()) {
        return Ok(());
    }
    let dir = directory()?;
    let _guard = lock(&dir)?;
    let data = serde_json::to_vec(plan)?;
    let mut bytes = digest(&data).into_bytes();
    bytes.extend(data);
    atomic(&dir.join(key), &bytes)?;
    maintain(&dir, false, true, false)?;
    Ok(())
}
fn scrub(dir: &Path) -> Result<bool> {
    for file in capsule_detect::files(dir)? {
        let path = dir.join(&file);
        if file
            .rsplit('/')
            .next()
            .is_some_and(|s| s.starts_with(".env."))
        {
            let text = fs::read_to_string(&path)?;
            let mut safe = String::new();
            for line in text.lines() {
                if let Some((key, value)) =
                    line.trim().trim_start_matches("export ").split_once('=')
                    && let Ok(key) = policy::key(key.trim())
                {
                    let v = if policy::secret(&key) {
                        // Keep only the public URI scheme as service evidence.
                        match value
                            .trim()
                            .trim_start_matches(['\'', '"'])
                            .split_once("://")
                            .map(|v| v.0)
                        {
                            Some("postgres" | "postgresql") => "postgresql://",
                            Some("redis") => "redis://",
                            Some("mysql") => "mysql://",
                            Some("mongodb") => "mongodb://",
                            Some("mariadb") => "mariadb://",
                            Some("valkey") => "valkey://",
                            _ => "",
                        }
                    } else if matches!(
                        key.as_str(),
                        "DEBUG" | "PORT" | "HOST" | "NODE_ENV" | "LOG_LEVEL"
                    ) && value
                        .trim()
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                    {
                        value
                    } else if value.trim_matches([' ', '\'', '"']).is_empty()
                        || value.trim().starts_with(['<', '$'])
                        || value.trim().starts_with("your")
                        || value.contains("changeme")
                    {
                        ""
                    } else {
                        "configured"
                    };
                    safe.push_str(&format!("{key}={v}\n"));
                }
            }
            fs::write(&path, safe)?;
        } else if fs::metadata(&path)?.len() < 2 * 1024 * 1024 {
            let bytes = fs::read(path)?;
            if let Ok(text) = std::str::from_utf8(&bytes)
                && text.lines().any(|line| {
                    line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----")
                        || line.contains("://")
                            && line.split_once("://").is_some_and(|(_, v)| {
                                v.split(['/', ' ', '\'', '"']).next().is_some_and(|h| {
                                    h.contains('@')
                                        && h.contains(':')
                                        && !h.contains(":$")
                                        && !h.ends_with("@example.com")
                                })
                            })
                })
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
#[derive(Clone, Copy)]
struct Network {
    connect: Duration,
    operation: Duration,
    retries: u64,
}

fn option(name: &str, value: Option<&str>, default: u64, min: u64, max: u64) -> Result<u64> {
    let Some(value) = value else {
        return Ok(default);
    };
    value
        .parse()
        .ok()
        .filter(|n| (min..=max).contains(n))
        .with_context(|| format!("{name} must be a whole number between {min} and {max}"))
}
impl Network {
    fn load(offline: bool) -> Result<Self> {
        let read = |k: &str, default, min, max| {
            let raw = if offline { None } else { std::env::var(k).ok() };
            option(k, raw.as_deref(), default, min, max)
        };
        Ok(Self {
            connect: Duration::from_secs(read("CAPSULE_GIT_CONNECT_TIMEOUT", 12, 1, 120)?),
            operation: Duration::from_secs(read("CAPSULE_GIT_TIMEOUT", 90, 1, 1800)?),
            retries: read("CAPSULE_GIT_RETRIES", 2, 0, 4)?,
        })
    }
}

async fn lease(dir: &Path) -> Result<fs::File> {
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("index.lock"))?;
    loop {
        match fs2::FileExt::try_lock_exclusive(&file) {
            Ok(()) => return Ok(file),
            Err(err) if err.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                sleep(Duration::from_millis(80)).await
            }
            Err(err) => return Err(err.into()),
        }
    }
}

fn observed(pinned: bool) -> u64 {
    if pinned {
        return 0;
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_nanos() as u64)
}

pub async fn snapshot(
    source: Source,
    req: &Request,
    exclude: Option<&Path>,
) -> Result<(Snapshot, bool, Option<String>)> {
    let Source::GitHub(url) = source else {
        return Ok((
            Snapshot::make(source, None, None, exclude).await?,
            false,
            None,
        ));
    };
    remote_snapshot(url, req).await
}

pub(crate) async fn remote_snapshot(
    url: String,
    req: &Request,
) -> Result<(Snapshot, bool, Option<String>)> {
    ensure!(
        matches!(source::parse(&url)?,Source::GitHub(canonical) if canonical==url),
        "Only normalized public GitHub URLs are supported"
    );
    let net = Network::load(req.offline)?;
    let dir = directory()?;
    timeout(net.operation,refresh(&dir,&url,req,net)).await.with_context(||format!(
        "GitHub operation timed out after {}s. Check connectivity, increase CAPSULE_GIT_TIMEOUT or use --offline for an existing snapshot",net.operation.as_secs()))?
}

async fn refresh(
    dir: &Path,
    url: &str,
    req: &Request,
    net: Network,
) -> Result<(Snapshot, bool, Option<String>)> {
    let mut retries = 0;
    loop {
        match attempt(dir, url.to_owned(), req, net).await {
            Err(e) if e.is::<source::Transient>() && !req.offline => {
                if retries >= net.retries {
                    anyhow::bail!(
                        "{e} after {} attempt(s). Use --offline for a previously cached revision",
                        retries + 1
                    )
                }
                let delay = Duration::from_millis(250 << retries);
                retries += 1;
                tracing::debug!(
                    retries,
                    delay_ms = delay.as_millis(),
                    "Retrying interrupted Git transfer"
                );
                sleep(delay).await;
            }
            result => return result,
        }
    }
}

async fn resolve(temp: &Path, url: &str, reference: &str, net: Network) -> Result<Vec<u8>> {
    let mut command = source::git(temp);
    command.args(["ls-remote", "--symref", "--exit-code", "--", url, reference]);
    timeout(net.connect,source::transfer(&mut command,net.connect)).await
        .map_err(|_|source::Transient("GitHub connection timed out. Check DNS and network access or increase CAPSULE_GIT_CONNECT_TIMEOUT"))?
}

async fn attempt(
    dir: &Path,
    url: String,
    req: &Request,
    net: Network,
) -> Result<(Snapshot, bool, Option<String>)> {
    let _guard = lease(dir).await?;
    let temp = tempfile::Builder::new().prefix("capsule-").tempdir()?;
    let request = req.branch.as_deref().unwrap_or("HEAD");
    let key = digest(format!(
        "{}#{}",
        url.to_ascii_lowercase(),
        req.branch
            .as_ref()
            .map_or_else(|| "HEAD".to_owned(), |s| format!("refs/heads/{s}"))
    ));
    let prefix = format!("repo-{key}");
    let mut branch = request.to_owned();
    let mut wanted = req.commit.clone();
    if !req.offline && wanted.is_none() {
        let reference = req
            .branch
            .as_ref()
            .map_or("HEAD".to_owned(), |s| format!("refs/heads/{s}"));
        let out = resolve(temp.path(), &url, &reference, net).await?;
        for line in String::from_utf8_lossy(&out).lines() {
            if let Some((v, _)) = line.split_once('\t') {
                if let Some(b) = v.strip_prefix("ref: refs/heads/") {
                    branch = source::branch(b)?;
                } else {
                    wanted = Some(source::sha(v)?);
                }
            }
        }
        ensure!(wanted.is_some(), "No Git revision returned");
    }
    let mut previous = None;
    if !req.fresh {
        let mut paths = Vec::new();
        for ent in fs::read_dir(dir)? {
            let ent = ent?;
            let n = ent.file_name();
            let name = n.to_string_lossy();
            if !name.starts_with(&prefix)
                || !valid(&name[prefix.len()..], 40)
                || !ent.file_type()?.is_dir()
            {
                continue;
            }
            if let Ok(e) = metadata(&ent.path())
                && e.repository.eq_ignore_ascii_case(&url)
                && name.ends_with(&e.commit)
            {
                paths.push((e, ent.path()));
            }
        }
        paths.sort_by_key(|(e, _)| std::cmp::Reverse((e.head_observed_ns, e.updated)));
        if wanted.is_some()
            && paths
                .iter()
                .filter(|(e, _)| wanted.as_ref().is_some_and(|s| e.commit.starts_with(s)))
                .count()
                > 1
        {
            anyhow::bail!("Ambiguous cached commit. Supply a full SHA")
        }
        if let Some((e, path)) = paths
            .iter()
            .find(|(e, _)| wanted.as_ref().is_none_or(|s| e.commit.starts_with(s)))
        {
            let root = temp.path().join("source");
            copy_tree(&path.join("tree"), &root, None, false)?;
            let mut entry = e.clone();
            if !req.offline && req.commit.is_none() {
                entry.updated = now();
                entry.head_observed_ns = observed(false);
                entry.branch = branch.clone();
                atomic(&path.join("meta.json"), &serde_json::to_vec(&entry)?)?;
            }
            let fallback = url
                .rsplit('/')
                .next()
                .unwrap_or("app")
                .trim_end_matches(".git")
                .to_owned();
            return Ok((
                Snapshot {
                    temp,
                    root,
                    origin: Origin {
                        source: url.clone(),
                        repository_url: Some(url),
                        commit: Some(e.commit.clone()),
                        path: ".".into(),
                    },
                    fallback,
                },
                true,
                Some(e.branch.clone()),
            ));
        }
        previous = paths.first().map(|(_, p)| p.join("tree"));
    }
    ensure!(
        !req.offline,
        "Offline snapshot unavailable or damaged. Run cap inspect online for this revision first"
    );
    // A cached SHA requires no network. On a miss use the same timed Git
    // handshake as branch resolution before fetching a pinned commit.
    if req.commit.is_some() {
        resolve(temp.path(), &url, "HEAD", net).await?;
    }
    let repo = source::clone_repo(
        temp.path(),
        &url,
        req.branch.as_deref(),
        req.commit.as_deref(),
        previous.as_deref(),
        net.connect,
    )
    .await?;
    let commit = source::head(&repo.canonicalize()?).context("Cannot identify Git commit")?;
    let root = temp.path().join("source");
    copy_tree(&repo, &root, None, false)?;
    let fallback = url
        .rsplit('/')
        .next()
        .unwrap_or("app")
        .trim_end_matches(".git")
        .to_owned();
    let snap = Snapshot {
        temp,
        root,
        origin: Origin {
            source: url.clone(),
            repository_url: Some(url.clone()),
            commit: Some(commit.clone()),
            path: ".".into(),
        },
        fallback,
    };
    let dest = dir.join(format!("{prefix}{commit}"));
    let staging = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(dir)?;
    let tree = staging.path().join("tree");
    copy_tree(&snap.root, &tree, None, false)?;
    if scrub(&tree)? {
        let head_observed_ns = if req.commit.is_some()
            && dest.is_dir()
            && !policy::is_link(&fs::symlink_metadata(&dest)?)
        {
            metadata(&dest).map_or(0, |e| e.head_observed_ns)
        } else {
            observed(req.commit.is_some())
        };
        let entry = Entry {
            repository: url,
            branch: branch.clone(),
            commit,
            timestamp: now(),
            updated: now(),
            fingerprint: fingerprint(&tree)?,
            engine: ENGINE.into(),
            head_observed_ns,
        };
        atomic(
            &staging.path().join("meta.json"),
            &serde_json::to_vec(&entry)?,
        )?;
        if dest.exists() {
            ensure!(
                !policy::is_link(&fs::symlink_metadata(&dest)?),
                "Unsafe cache path"
            );
            let old = staging
                .path()
                .with_file_name(format!(".old-{}", uuid::Uuid::new_v4()));
            fs::rename(&dest, &old)?;
            if let Err(e) = fs::rename(staging.path(), &dest) {
                fs::rename(&old, &dest)?;
                return Err(e.into());
            }
            fs::remove_dir_all(old)?;
        } else {
            fs::rename(staging.path(), &dest)?;
        }
        maintain(dir, false, true, false)?;
    }
    Ok((snap, false, Some(branch)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_network_settings() {
        assert_eq!(option("RETRIES", None, 2, 0, 4).ok(), Some(2));
        assert_eq!(option("RETRIES", Some("0"), 2, 0, 4).ok(), Some(0));
        for n in ["-1", "5", "foo", ""] {
            assert!(option("RETRIES", Some(n), 2, 0, 4).is_err());
        }
    }

    #[tokio::test]
    async fn two_commits_refresh_and_failed_fetch_preserves_cache() -> Result<()> {
        let work = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        let root = work.path();
        let remote = root.join("origin");
        let run = async |args: &[&str]| -> Result<()> {
            let out = source::git(root).args(args).output().await?;
            ensure!(
                out.status.success(),
                "Local Git fixture failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            Ok(())
        };
        run(&["init", "--quiet", "--initial-branch=main", "origin"]).await?;
        run(&["-C", "origin", "config", "uploadpack.allowFilter", "true"]).await?;
        let url = format!(
            "file:///{}",
            remote
                .to_string_lossy()
                .trim_start_matches(r"\\?\")
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        let net = Network {
            retries: 0,
            ..Network::load(true)?
        };
        let req = Request::default();
        let record = async |version: &str| -> Result<_> {
            fs::write(remote.join("app.py"), version)?;
            fs::write(remote.join("requirements.txt"), "flask")?;
            run(&["-C", "origin", "add", "app.py", "requirements.txt"]).await?;
            run(&[
                "-C",
                "origin",
                "-c",
                "user.name=Capsule Tests",
                "-c",
                "user.email=capsule@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ])
            .await?;
            refresh(cache.path(), &url, &req, net).await
        };
        let (first, cached, _) = record("first").await?;
        assert!(!cached);
        assert!(refresh(cache.path(), &url, &req, net).await?.1);
        let (second, cached, _) = record("second").await?;
        assert!(!cached);
        assert_ne!(first.origin.commit, second.origin.commit);
        assert_ne!(plan_key(&first, &req)?, plan_key(&second, &req)?);
        assert_eq!(fs::read_to_string(first.root.join("app.py"))?, "first");
        assert_eq!(fs::read_to_string(second.root.join("app.py"))?, "second");
        let pin = Request {
            commit: first.origin.commit,
            ..Request::default()
        };
        assert!(refresh(cache.path(), &url, &pin, net).await?.1);
        fs::rename(&remote, root.join("unavailable"))?;
        assert!(refresh(cache.path(), &url, &req, net).await.is_err());
        let offline = Request {
            offline: true,
            ..Request::default()
        };
        let (hit, cached, _) = refresh(cache.path(), &url, &offline, net).await?;
        assert!(cached);
        assert_eq!(hit.origin.commit, second.origin.commit);
        Ok(())
    }

    #[test]
    fn templates_keep_detection_without_secret_values() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join(".env.example");
        fs::write(
            &file,
            "DATABASE_URL=postgresql://test:private-value@localhost/app\nAPP_ORIGIN=http://localhost:3000\nSESSION_SECRET=\nDEBUG=false",
        )?;
        let detect = || {
            capsule_detect::env::discover(dir.path(), &[], &Default::default(), Default::default())
        };
        let before = detect()?;
        assert!(scrub(dir.path())?);
        assert!(!fs::read_to_string(file)?.contains("private-value"));
        assert_eq!(
            serde_json::to_value(before)?,
            serde_json::to_value(detect()?)?
        );
        Ok(())
    }
}
