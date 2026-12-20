use crate::{Proposal, edits};
use anyhow::{Context, Result, ensure};
use capsule_context::Redactor;
use capsule_core::project_tests::TestResult;
use capsule_core::{source::copy_tree, store::now};
use capsule_security as policy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempDir};
use uuid::Uuid;
mod verification;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    pub id: String,
    pub instance_id: String,
    pub timestamp: u64,
    pub proposal: Proposal,
    pub files: Vec<String>,
    pub fingerprint: String,
    pub proposed_fingerprint: String,
    pub diff: String,
    pub automatic: bool,
    pub validation: String,
    pub status: String,
    pub verification: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub build: Option<bool>,
    #[serde(default)]
    pub tests: Option<bool>,
    #[serde(default)]
    pub http: Option<bool>,
    #[serde(default)]
    pub test_results: Vec<TestResult>,
    #[serde(default)]
    pub deployed: bool,
}

pub struct Engine {
    home: PathBuf,
    instance: String,
    directory: PathBuf,
    work: PathBuf,
}

fn regular(path: &Path, directory: bool) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    ensure!(
        !policy::is_link(&m) && if directory { m.is_dir() } else { m.is_file() },
        "Patch storage refuses links and special files"
    );
    Ok(())
}

fn private_directory(path: &Path) -> Result<PathBuf> {
    if !path.try_exists()? {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(path)?;
    }
    regular(path, true)?;
    Ok(path.canonicalize()?)
}

// Length prefixes prevent path/content boundaries from aliasing. Include directory
// entries and Unix permission bits so an edited workspace cannot be discarded.
fn fingerprint(root: &Path) -> Result<String> {
    regular(root, true)?;
    let mut hash = Sha256::new();
    let mut dirs = vec![root.to_path_buf()];
    let (mut entries, mut total) = (0u32, 0u64);
    let mut buf = vec![0u8; 65536];
    while let Some(dir) = dirs.pop() {
        let mut children = fs::read_dir(dir)?.collect::<std::io::Result<Vec<_>>>()?;
        children.sort_by_key(|e| e.file_name());
        for child in children {
            let path = child.path();
            let m = fs::symlink_metadata(&path)?;
            ensure!(
                !policy::is_link(&m) && (m.is_dir() || m.is_file()),
                "Unexpected link or device in patch workspace"
            );
            entries += 1;
            total = total.saturating_add(if m.is_file() { m.len() } else { 0 });
            ensure!(
                entries <= 30010 && total <= (513 << 20),
                "Oversized patch workspace"
            );
            let rel = path
                .strip_prefix(root)?
                .to_str()
                .context("Non-UTF8 path in patch workspace")?
                .replace('\\', "/");
            hash.update([u8::from(m.is_dir())]);
            hash.update((rel.len() as u64).to_le_bytes());
            hash.update(rel.as_bytes());
            if m.is_dir() {
                dirs.push(path);
            } else {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    ensure!(
                        m.nlink() == 1,
                        "Hard links are not allowed in patch workspaces"
                    );
                    hash.update(m.mode().to_le_bytes());
                }
                hash.update(m.len().to_le_bytes());
                let mut file = File::open(path)?;
                let mut left = m.len();
                while left > 0 {
                    let n = file.read(&mut buf)? as u64;
                    ensure!(n > 0 && n <= left, "Source changed while hashing");
                    hash.update(&buf[..n as usize]);
                    left -= n;
                }
            }
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}

struct Stage {
    _temp: TempDir,
    root: PathBuf,
    fingerprint: String,
    proposed_fingerprint: String,
    edits: edits::Preview,
}

impl Engine {
    pub fn new(data_dir: &Path, instance: &str) -> Result<Self> {
        policy::name(instance)?;
        let base = private_directory(data_dir)?;
        let home = private_directory(&base.join("patches"))?;
        let key = format!("{:x}", Sha256::digest(instance.to_ascii_lowercase()));
        let directory = private_directory(&home.join(key))?;
        let work = private_directory(&directory.join("workspaces"))?;
        Ok(Self {
            directory,
            work,
            home: base,
            instance: instance.to_owned(),
        })
    }

    fn lock(&self) -> Result<File> {
        regular(&self.directory, true)?;
        regular(&self.work, true)?;
        let name = self.directory.join("patch.lock");
        if name.try_exists()? {
            regular(&name, false)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(name)?;
        fs2::FileExt::try_lock_exclusive(&file)
            .context("Patch operation in progress. Try again after it completes")?;
        Ok(file)
    }

    fn record(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            Uuid::parse_str(id).is_ok_and(|v| v.to_string() == id),
            "Use a patch ID from cap patches"
        );
        Ok(self.directory.join(format!("{id}.json")))
    }

    fn save(&self, p: &Patch) -> Result<()> {
        let mut p = p.clone();
        p.update_stage();
        let dest = self.record(&p.id)?;
        if dest.try_exists()? {
            regular(&dest, false)?;
        }
        let mut temp = NamedTempFile::new_in(&self.directory)?;
        serde_json::to_writer(&mut temp, &p)?;
        temp.flush()?;
        temp.as_file().sync_all()?;
        temp.persist(dest)?;
        Ok(())
    }

    fn load(&self, id: &str) -> Result<Patch> {
        let path = self.record(id)?;
        regular(&path, false)
            .context("Patch not found or unsafe. Run cap patches to check the ID")?;
        ensure!(
            fs::metadata(&path)?.len() <= 2 << 20,
            "Oversized patch record"
        );
        let mut p: Patch =
            serde_json::from_slice(&fs::read(path)?).context("Damaged patch record")?;
        ensure!(
            p.id == id && crate::proposal::printable(&p.diff),
            "Invalid patch record"
        );
        p.proposal.validate()?;
        // The atomic directory rename is the commit point. If the process died
        // between a rename and the next metadata write, reconcile under lock.
        if matches!(p.status.as_str(), "applying" | "reverting") {
            let path = self.work.join(id);
            p.status=if path.try_exists()? {
                ensure!(fingerprint(&path)?==p.proposed_fingerprint,
                    "Interrupted operation left an unexpected workspace. Preserve it for manual review");
                "applied"
            } else if p.status=="reverting" {
                "reverted"
            } else {
                "proposed"
            }.into();
            self.save(&p)?;
        }
        p.update_stage();
        Ok(p)
    }

    pub fn get(&self, id: &str) -> Result<Patch> {
        let _lock = self.lock()?;
        self.load(id)
    }

    pub fn list(&self) -> Result<Vec<Patch>> {
        let _lock = self.lock()?;
        let mut items = Vec::new();
        for entry in fs::read_dir(&self.directory)? {
            let entry = entry?;
            let file = entry.file_name();
            if let Some(id) = file.to_str().and_then(|s| s.strip_suffix(".json")) {
                items.push(self.load(id)?);
            }
        }
        items.sort_by(|x, y| (y.timestamp, &y.id).cmp(&(x.timestamp, &x.id)));
        Ok(items)
    }

    fn stage(&self, root: &Path, proposal: &Proposal, redactor: &Redactor) -> Result<Stage> {
        proposal.validate()?;
        ensure!(!proposal.changes.is_empty(), "No proposed edits");
        regular(root, true)?;
        ensure!(
            !self.directory.starts_with(root.canonicalize()?),
            "Keep Capsule data outside the application source"
        );
        let temp = TempDir::new_in(&self.work)?;
        let dest = temp.path().join("source");
        copy_tree(root, &dest, None, false)?;
        let original = fingerprint(&dest)?;
        let preview = edits::prepare(&dest, proposal, redactor)?;
        let result = fingerprint(&dest)?;
        ensure!(original != result, "Patch does not change the application");
        Ok(Stage {
            _temp: temp,
            root: dest,
            edits: preview,
            fingerprint: original,
            proposed_fingerprint: result,
        })
    }

    pub fn propose(
        &self,
        root: &Path,
        instance_id: &str,
        proposal: &Proposal,
        redactor: &Redactor,
    ) -> Result<Patch> {
        let _lock = self.lock()?;
        let s = self.stage(root, proposal, redactor)?;
        let p = Patch {
            id: Uuid::new_v4().to_string(),
            instance_id: policy::name(instance_id)?,
            timestamp: now(),
            proposal: proposal.clone(),
            files: s.edits.files,
            fingerprint: s.fingerprint,
            proposed_fingerprint: s.proposed_fingerprint,
            diff: s.edits.diff,
            automatic: s.edits.automatic,
            validation: "passed".into(),
            status: "proposed".into(),
            verification: "unverified".into(),
            source: "AI proposal".into(),
            stage: "Validated".into(),
            build: None,
            tests: None,
            http: None,
            test_results: vec![],
            deployed: false,
        };
        ensure!(!self.record(&p.id)?.try_exists()?, "Patch ID collision");
        self.save(&p)?;
        Ok(p)
    }

    /// Replay validated operations and compare both the complete tree and the
    /// exact reviewed diff. The source path is never a write destination.
    pub fn apply(&self, id: &str, root: &Path) -> Result<PathBuf> {
        let _lock = self.lock()?;
        let mut p = self.load(id)?;
        ensure!(
            matches!(p.status.as_str(), "proposed" | "reverted"),
            "Patch is already applied"
        );
        let dest = self.work.join(id);
        ensure!(
            !dest.try_exists()?,
            "Existing patch workspace found. Review it before retrying"
        );
        let s = self.stage(root, &p.proposal, &Redactor::new(&[]))?;
        ensure!(
            p.fingerprint == s.fingerprint
                && p.proposed_fingerprint == s.proposed_fingerprint
                && p.diff == s.edits.diff
                && p.files == s.edits.files
                && p.automatic == s.edits.automatic,
            "The source or patch changed after review. Request a fresh proposal"
        );
        let original = p.clone();
        p.status = "applying".into();
        p.deployed = false;
        p.verification = "unverified".into();
        p.build = None;
        p.http = None;
        p.tests = None;
        p.test_results.clear();
        self.save(&p)?;
        if let Err(e) = fs::rename(&s.root, &dest) {
            self.save(&original)?;
            return Err(e.into());
        }
        p.status = "applied".into();
        if let Err(e) = self.save(&p) {
            fs::rename(&dest, &s.root)?;
            self.save(&original)?;
            return Err(e);
        }
        Ok(dest)
    }

    fn existing(&self, p: &Patch) -> Result<PathBuf> {
        ensure!(p.status == "applied", "Patch has no active workspace");
        let path = self.work.join(&p.id);
        ensure!(
            fingerprint(&path)? == p.proposed_fingerprint,
            "Private workspace changed. Back up your edits before attempting recovery"
        );
        Ok(path)
    }

    pub fn workspace(&self, id: &str) -> Result<PathBuf> {
        let _lock = self.lock()?;
        self.existing(&self.load(id)?)
    }

    pub fn verify(&self, id: &str, passed: bool) -> Result<()> {
        let _lock = self.lock()?;
        let mut p = self.load(id)?;
        self.existing(&p)?;
        p.verification = if passed { "passed" } else { "failed" }.into();
        self.save(&p)
    }

    /// Associate a recovery chain with the instance that actually reached
    /// readiness. Only the exact final workspace completed verification.
    pub fn deployed(
        &self,
        id: &str,
        operation: &str,
        deployment: &str,
        final_patch: bool,
    ) -> Result<()> {
        let _lock = self.lock()?;
        let mut p = self.load(id)?;
        ensure!(
            p.instance_id == operation,
            "Patch does not belong to this recovery operation"
        );
        self.existing(&p)?;
        p.instance_id = policy::name(deployment)?;
        p.deployed = final_patch;
        if final_patch {
            ensure!(
                p.tests != Some(false),
                "Cannot deploy a patch with failing tests"
            );
            p.build = Some(true);
            p.http = Some(true);
        }
        p.verification = if final_patch { "passed" } else { "superseded" }.into();
        self.save(&p)
    }

    pub fn revert(&self, id: &str) -> Result<()> {
        let _lock = self.lock()?;
        let mut p = self.load(id)?;
        let path = self.existing(&p)?;
        let temp = TempDir::new_in(&self.work)?;
        let old = temp.path().join("reverted");
        p.status = "reverting".into();
        self.save(&p)?;
        fs::rename(&path, &old)?;
        p.status = "reverted".into();
        if let Err(e) = self.save(&p) {
            fs::rename(&old, &path)?;
            return Err(e);
        }
        temp.close()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Change;

    #[test]
    fn interrupted_journal_reconciles_the_rename_commit_point() -> Result<()> {
        let temp = TempDir::new()?;
        let source = temp.path().join("site");
        fs::create_dir(&source)?;
        fs::write(source.join("index.html"), "<title>Site</title>")?;
        let engine = Engine::new(&temp.path().join("private"), "site")?;
        let proposal = Proposal {
            category: "port_conflict".into(),
            summary: "Change internal port".into(),
            evidence: vec![],
            changes: vec![Change {
                kind: "update_port".into(),
                target: "port".into(),
                value: "8044".into(),
                original: String::new(),
            }],
            requires_confirmation: true,
        };
        let mut p = engine.propose(&source, "test-instance", &proposal, &Redactor::new(&[]))?;
        p.status = "applying".into();
        engine.save(&p)?;
        assert_eq!(engine.get(&p.id)?.status, "proposed");
        engine.apply(&p.id, &source)?;
        engine.save(&p)?;
        assert_eq!(engine.get(&p.id)?.status, "applied");
        p.status = "reverting".into();
        engine.save(&p)?;
        assert_eq!(engine.get(&p.id)?.status, "applied");
        engine.revert(&p.id)?;
        engine.save(&p)?;
        assert_eq!(engine.get(&p.id)?.status, "reverted");
        Ok(())
    }
}
