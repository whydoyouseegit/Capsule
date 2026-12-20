use super::lines::File;
use crate::intelligence::worker::home;
use anyhow::{Context, Result, ensure};
use capsule_context::Redactor;
use capsule_core::project_tests::TestCommand;
use capsule_patches::{Engine, Patch};
use std::io::Write;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Action {
    Apply,
    Reject,
    Revert,
    Export,
    Sequence,
    Verify,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Apply => "Apply to a new private workspace",
            Self::Reject => "Reject this proposal",
            Self::Revert => "Discard this private workspace",
            Self::Export => "Export this patch",
            Self::Sequence => "Export the applied sequence",
            Self::Verify => "Verify in isolated Docker containers",
        }
    }
}

pub(super) enum Update {
    List { items: Vec<Patch>, notice: String },
    Original(File),
    Confirm(Review),
}

pub(super) fn load(name: &str, notice: String) -> Result<Update> {
    let db = Engine::new(&home()?, name)?;
    Ok(Update::List {
        items: db.list()?,
        notice,
    })
}

fn unchanged(db: &Engine, p: &Patch) -> Result<()> {
    ensure!(
        serde_json::to_value(db.get(&p.id)?)? == serde_json::to_value(p)?,
        "Patch changed after review. Refresh and review it again"
    );
    Ok(())
}

pub(super) async fn original(name: String, p: Patch, file: String) -> Result<Update> {
    let db = Engine::new(&home()?, &name)?;
    unchanged(&db, &p)?;
    let snapshot = db.snapshot(&p.id, true).await?;
    let raw = db.original(&p.id, &snapshot.root, &file)?;
    Ok(Update::Original(File::original(file, &raw)))
}

pub(super) struct Review {
    pub action: Action,
    pub detail: String,
    tests: Vec<TestCommand>,
    sequence: Vec<String>,
}

fn chain(items: &[Patch], p: &Patch) -> Result<Vec<String>> {
    ensure!(
        p.status == "applied",
        "Select an applied patch to export its sequence"
    );
    let mut ids = vec![p.id.clone()];
    let mut next = p;
    while let Some(previous) = items.iter().find(|item| {
        item.status == "applied"
            && item.instance_id == p.instance_id
            && item.proposed_fingerprint == next.fingerprint
    }) {
        ensure!(!ids.contains(&previous.id), "Patch chain contains a cycle");
        ids.push(previous.id.clone());
        next = previous;
    }
    ids.reverse();
    Ok(ids)
}

impl Review {
    pub fn prepare(action: Action, name: &str, p: &Patch, offline: bool) -> Result<Update> {
        let db = Engine::new(&home()?, name)?;
        unchanged(&db, p)?;
        let mut detail = format!(
            "{}?\n{}\n\n{}\n\n",
            action.label(),
            p.id,
            p.proposal.summary
        );
        let mut tests = Vec::new();
        let mut sequence = Vec::new();
        match action {
            Action::Apply => {
                ensure!(
                    matches!(p.status.as_str(), "proposed" | "reverted"),
                    "Select a proposed or reverted patch"
                );
                detail.push_str("Apply the reviewed changes without running code. The original source and live deployment stay unchanged. Verify separately with V.\n\n");
                detail.push_str(&p.diff);
            }
            Action::Reject => {
                ensure!(
                    p.status == "proposed",
                    "Only a pending proposal can be rejected"
                );
                detail.push_str("Its diff will stay in patch history.");
            }
            Action::Revert => {
                ensure!(p.status == "applied", "Select an applied patch");
                detail.push_str("The source and running deployment will stay unchanged. The engine refuses to discard local edits.");
            }
            Action::Verify => {
                ensure!(
                    p.status == "applied",
                    "Apply the proposal to a private workspace first"
                );
                ensure!(!offline, "Verification requires an online Docker build");
                tests = db.verification_tests(&p.id)?;
                detail.push_str("Launch a fresh build and HTTP readiness probe. Build steps can download dependencies and execute project code. Tests run separately from the live instance.\n");
                if tests.is_empty() {
                    detail.push_str("\nNo supported test command detected.");
                }
                for test in &tests {
                    detail.push_str(&format!(
                        "\n{}\n{} MiB RAM / {} CPU / {} PIDs\n",
                        test.command,
                        test.memory / 1048576,
                        test.cpu,
                        test.pids
                    ));
                    if let Some(script) = &test.script {
                        detail.push_str(&format!("Script: {script}\n"))
                    }
                    if !test.services.is_empty() {
                        detail.push_str(&format!("Services: {}\n", test.services.join(", ")))
                    }
                }
            }
            Action::Sequence | Action::Export => {
                if action == Action::Sequence {
                    sequence = chain(&db.list()?, p)?;
                    detail.push_str("Applied patches through this revision\n");
                    detail.push_str(&sequence.join("\n"));
                    detail.push_str("\n\n");
                }
                detail.push_str("Create a new .patch file under Capsule's private intelligence directory. No source files will be edited.");
            }
        }
        let detail = Redactor::new(&[]).clean(&detail);
        Ok(Update::Confirm(Self {
            action,
            detail,
            tests,
            sequence,
        }))
    }

    pub async fn run(
        self,
        name: &str,
        p: &Patch,
        offline: bool,
        cancel: CancellationToken,
    ) -> Result<Update> {
        let dir = home()?;
        let db = Engine::new(&dir, name)?;
        unchanged(&db, p)?;
        ensure!(!cancel.is_cancelled(), "Cancelled");
        let text = match self.action {
            Action::Apply => {
                let snapshot = db.snapshot(&p.id, true).await?;
                unchanged(&db, p)?;
                ensure!(!cancel.is_cancelled(), "Cancelled");
                db.apply(&p.id, &snapshot.root)?;
                "Applied to a private workspace. Press V to verify.".into()
            }
            Action::Revert => {
                db.revert(&p.id)?;
                "Private workspace reverted. Running containers unchanged.".into()
            }
            Action::Reject => {
                db.reject(&p.id)?;
                "Proposal rejected.".into()
            }
            Action::Verify => {
                ensure!(
                    serde_json::to_value(&self.tests)?
                        == serde_json::to_value(db.verification_tests(&p.id)?)?,
                    "Test plan changed. Review verification again."
                );
                let result = capsule_core::management::CANCEL
                    .scope(cancel, db.verify_workspace(&p.id, offline))
                    .await;
                match result {
                    Ok(patch) => format!("Verification: {}", patch.verification),
                    Err(e) => format!(
                        "Verification stopped. {}",
                        Redactor::new(&[]).clean(&e.to_string())
                    ),
                }
            }
            Action::Sequence | Action::Export => {
                let text = if self.action == Action::Sequence {
                    ensure!(
                        chain(&db.list()?, p)? == self.sequence,
                        "Sequence changed. Review it again"
                    );
                    let first = self.sequence.first().context("No sequence selected")?;
                    let snapshot = db.snapshot(first, true).await?;
                    db.export_sequence(&self.sequence, &snapshot.root)?
                } else {
                    let snapshot = db.snapshot(&p.id, true).await?;
                    db.export_sequence(std::slice::from_ref(&p.id), &snapshot.root)?
                };
                ensure!(
                    Redactor::new(&[]).clean(&text) == text,
                    "Export blocked. Sensitive content detected."
                );
                ensure!(!cancel.is_cancelled(), "Cancelled");
                let path = dir.join(format!("{}-{}.patch", name, uuid::Uuid::new_v4()));
                let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
                temp.write_all(text.as_bytes())?;
                temp.as_file().sync_all()?;
                temp.persist_noclobber(&path)?;
                format!("Exported {}", path.display())
            }
        };
        load(name, text)
    }
}
