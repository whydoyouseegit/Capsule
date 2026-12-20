//! Patch review, checked replay, and verification in temporary deployments.
use super::*;
use capsule_core::{
    cache,
    project_tests::{self, Sandbox, TestCommand},
    source::{Snapshot, Source},
    store::Store,
};
use std::collections::BTreeSet;

impl Patch {
    pub(super) fn update_stage(&mut self) {
        if self.source.is_empty() {
            self.source = "AI proposal".into();
        }
        self.stage = match self.status.as_str() {
            "reverted" => "Reverted",
            "rejected" => "Rejected",
            "applied"
                if self.verification == "failed"
                    || [self.tests, self.build, self.http].contains(&Some(false)) =>
            {
                "Failed"
            }
            "applied"
                if self.build == Some(true)
                    && self.http == Some(true)
                    && self.verification == "passed" =>
            {
                "Verified"
            }
            "applied" if self.build == Some(true) => "Build passed",
            "applied" => "Applied",
            _ if self.validation == "passed" => "Validated",
            _ => "Proposed",
        }
        .into();
    }
}

impl Engine {
    pub fn reject(&self, id: &str) -> Result<()> {
        let _lock = self.lock()?;
        let mut p = self.load(id)?;
        ensure!(
            p.status == "proposed",
            "Only an unapplied proposal can be rejected"
        );
        p.status = "rejected".into();
        self.save(&p)
    }

    pub async fn current_snapshot(&self, offline: bool) -> Result<Snapshot> {
        let i = Store::open()?.get(&self.instance)?;
        if let Some(active) = self
            .list()?
            .into_iter()
            .find(|p| p.instance_id == i.deployment.id && p.status == "applied" && p.deployed)
        {
            return Snapshot::make(Source::Local(self.workspace(&active.id)?), None, None, None)
                .await;
        }
        project_tests::original(&i.origin, offline).await
    }

    pub async fn snapshot(&self, id: &str, offline: bool) -> Result<Snapshot> {
        let p = self.get(id)?;
        let current = Store::open()?.lookup(&self.instance)?;
        if let Some(i) = &current {
            ensure!(
                i.deployment.id == p.instance_id,
                "The instance changed. Request a new patch"
            );
        }
        let base = if let Some(prev) = self.list()?.into_iter().find(|other| {
            other.instance_id == p.instance_id
                && other.status == "applied"
                && other.proposed_fingerprint == p.fingerprint
        }) {
            Snapshot::make(Source::Local(self.workspace(&prev.id)?), None, None, None).await?
        } else {
            let origin = if let Some(i) = current {
                i.origin
            } else {
                let id = Uuid::parse_str(&p.instance_id)?;
                let dir = self.home.join("failures");
                regular(&dir, true)?;
                let path = dir.join(format!("{id}.json"));
                regular(&path, false).context("Failed operation record unavailable")?;
                ensure!(
                    fs::metadata(&path)?.len() <= 2 << 20,
                    "Oversized failure report"
                );
                let record: serde_json::Value = serde_json::from_slice(&fs::read(path)?)?;
                serde_json::from_value(record["origin"].clone())?
            };
            project_tests::original(&origin, offline).await?
        };
        ensure!(
            fingerprint(&base.root)? == p.fingerprint,
            "The original version changed. Request a fresh proposal"
        );
        Ok(base)
    }

    fn replay(&self, p: &Patch, root: &Path) -> Result<Stage> {
        let stage = self.stage(root, &p.proposal, &Redactor::new(&[]))?;
        ensure!(
            stage.fingerprint == p.fingerprint
                && stage.proposed_fingerprint == p.proposed_fingerprint
                && stage.edits.diff == p.diff
                && stage.edits.files == p.files
                && stage.edits.automatic == p.automatic,
            "Patch no longer applies to this source version"
        );
        Ok(stage)
    }

    pub fn original(&self, id: &str, root: &Path, path: &str) -> Result<String> {
        let _lock = self.lock()?;
        let p = self.load(id)?;
        let checked = self.replay(&p, root)?;
        ensure!(
            checked.edits.files.iter().any(|f| f == path),
            "Choose a file changed by this patch"
        );
        let file = root.join(path);
        if !file.try_exists()? {
            return Ok("(New file)".into());
        }
        regular(&file, false)?;
        Ok(Redactor::new(&[]).clean(&fs::read_to_string(file)?))
    }

    /// Replay every edit on a throwaway copy. Collapse repeated edits to a file
    /// into one hunk against the starting tree, including newly created files.
    pub fn export_sequence(&self, ids: &[String], root: &Path) -> Result<String> {
        let _lock = self.lock()?;
        ensure!(
            !ids.is_empty() && ids.len() <= 64,
            "Choose one to 64 patches"
        );
        let mut unique = BTreeSet::new();
        let mut paths = BTreeSet::new();
        let mut previous: Option<Stage> = None;
        let mut instance = None;
        for id in ids {
            let p = self.load(id)?;
            ensure!(unique.insert(id), "Duplicate patch in sequence");
            ensure!(
                ids.len() == 1 || p.status == "applied",
                "A sequence requires applied patches"
            );
            ensure!(
                instance.get_or_insert_with(|| p.instance_id.clone()) == &p.instance_id,
                "Mixed instance revisions"
            );
            let replay = self.replay(&p, previous.as_ref().map_or(root, |s| &s.root))?;
            paths.extend(p.files);
            previous = Some(replay);
        }
        let end = previous.context("Select patches")?;
        let mut diff = String::new();
        for path in paths {
            let old = root.join(&path);
            let before = if old.try_exists()? {
                regular(&old, false)?;
                Some(fs::read_to_string(old)?)
            } else {
                None
            };
            let after = fs::read_to_string(end.root.join(&path))?;
            if before.as_deref() != Some(&after) {
                crate::diff::append(&mut diff, &path, before.as_deref(), &after);
            }
        }
        ensure!(!diff.is_empty(), "Selected edits cancel each other out");
        ensure!(
            Redactor::new(&[]).redact(&diff).1 == 0,
            "Export would include a potential secret"
        );
        Ok(diff)
    }

    pub fn record_checks(
        &self,
        id: &str,
        build: Option<bool>,
        http: Option<bool>,
        tests: Option<bool>,
        results: &[TestResult],
    ) -> Result<()> {
        let _lock = self.lock()?;
        let mut p = self.load(id)?;
        self.existing(&p)?;
        ensure!(
            tests != Some(true)
                || !results.is_empty() && results.iter().all(|r| r.passed && r.exit_code == 0),
            "Passing tests require results"
        );
        p.build = build;
        p.http = http;
        p.tests = tests;
        p.test_results = results.to_vec();
        for result in &mut p.test_results {
            result.output.clear();
            result.test.script = None;
        }
        p.verification = if [build, http, tests].contains(&Some(false)) {
            "failed"
        } else if build == Some(true) && http == Some(true) {
            "passed"
        } else {
            "unverified"
        }
        .into();
        self.save(&p)
    }

    fn verification_plan(&self, id: &str, root: &Path) -> Result<capsule_detect::Plan> {
        let mut plan = project_tests::inspect(root, &self.instance, None)?;
        ensure!(plan.runnable, "Patch did not produce a runnable plan");
        if let Some(i) = Store::open()?.lookup(&self.instance)? {
            ensure!(
                i.deployment.id == self.get(id)?.instance_id,
                "Instance replaced. Review a new proposal"
            );
            for svc in i.deployment.services {
                if !plan
                    .configured
                    .iter()
                    .any(|s| s.kind.cache() == svc.spec.kind.cache())
                {
                    let mut spec = svc.spec;
                    spec.persistent = false;
                    plan.configured.push(spec);
                }
            }
        }
        Ok(plan)
    }

    pub fn verification_tests(&self, id: &str) -> Result<Vec<TestCommand>> {
        let root = self.workspace(id)?;
        let plan = self.verification_plan(id, &root)?;
        project_tests::commands(&root, &plan, "")
    }

    pub async fn verify_workspace(&self, id: &str, offline: bool) -> Result<Patch> {
        ensure!(
            !offline,
            "Patch verification needs an online build. Original project unchanged"
        );
        let workspace = self.workspace(id)?;
        let s = Snapshot::make(Source::Local(workspace), None, None, None).await?;
        ensure!(
            fingerprint(&s.root)? == self.get(id)?.proposed_fingerprint,
            "Patch workspace changed"
        );
        let mut plan = self.verification_plan(id, &s.root)?;
        plan.external_port = Some(
            std::net::TcpListener::bind(("127.0.0.1", 0))?
                .local_addr()?
                .port(),
        );
        let build = s.context(&plan)?;
        let config = s.temp.path().join("client");
        fs::create_dir(&config)?;
        let engine = capsule_runtime::Engine::connect().await?;
        let mut sandbox = Sandbox::new(engine.clone(), &plan)?;
        sandbox.d.fingerprint = cache::fingerprint(&build)?;
        let (mut built, mut http, mut tests) = (None, None, None);
        let mut results = vec![];
        let result: Result<()> = async {
            let relay = project_tests::bounded("Verification build", 1200, async {
                let relay = engine.prepare(&mut sandbox.d, &config).await?;
                built = Some(false);
                engine
                    .build(&mut sandbox.d, &plan, &build, &config, true)
                    .await?;
                built = Some(true);
                self.record_checks(id, built, None, None, &[])?;
                Ok(relay)
            })
            .await?;
            let jobs = project_tests::commands(&s.root, &plan, &sandbox.d.image_id)?;
            if !jobs.is_empty() {
                tests = Some(false);
                results =
                    project_tests::run_suite(&s.root, &plan, &sandbox.d.image_id, &jobs, &engine)
                        .await?;
                ensure!(
                    results.iter().all(|r| r.passed),
                    "Project tests failed. Inspect the test exit codes in the patch record"
                );
                tests = Some(true);
            }
            project_tests::bounded("Verification readiness", 600, async {
                let values = sandbox.provision(&plan, &config).await?;
                let cmd = if plan.language == "Docker" {
                    plan.start.as_deref().map(policy::argv).transpose()?
                } else {
                    None
                };
                http = Some(false);
                engine.create(&mut sandbox.d, cmd, &values, &relay).await?;
                engine.start(&sandbox.d).await?;
                engine.ready(&sandbox.d).await?;
                http = Some(true);
                Ok(())
            })
            .await
        }
        .await;
        let cleanup = sandbox.cleanup().await;
        self.record_checks(id, built, http, tests, &results)?;
        if result.is_err() {
            self.verify(id, false)?;
        }
        cleanup?;
        result?;
        self.get(id)
    }
}
