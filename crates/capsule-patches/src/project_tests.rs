//! Resolve the actual deployed source before selecting project tests.
use anyhow::{Result, ensure};
pub use capsule_core::project_tests::{TestCommand, TestResult, original};
use capsule_core::{
    project_tests::{commands, inspect, run_suite},
    source::Snapshot,
    store::{self, Instance, Store},
};
use capsule_detect::Plan;
use capsule_runtime::Engine;

async fn inspect_instance(name: &str, offline: bool) -> Result<(Instance, Snapshot, Plan)> {
    let i = Store::open()?.get(name)?;
    let home = store::root()?.join("intelligence");
    let s = if home.try_exists()? {
        crate::Engine::new(&home, name)?
            .current_snapshot(offline)
            .await?
    } else {
        original(&i.origin, offline).await?
    };
    ensure!(
        Store::open()?.get(name)?.deployment.id == i.deployment.id,
        "Instance changed during discovery. Recheck the test plan"
    );
    let p = inspect(&s.root, name, Some(&i.deployment))?;
    Ok((i, s, p))
}

pub async fn discover(name: &str, offline: bool) -> Result<Vec<TestCommand>> {
    let (i, s, p) = inspect_instance(name, offline).await?;
    commands(&s.root, &p, &i.deployment.image_id)
}

pub async fn execute(
    name: &str,
    approved: &[TestCommand],
    offline: bool,
) -> Result<Vec<TestResult>> {
    let _guard = Store::open()?.lock(name)?;
    let (i, s, p) = inspect_instance(name, offline).await?;
    let engine = Engine::connect().await?.offline(offline);
    engine.verify(&i.deployment).await?;
    run_suite(&s.root, &p, &i.deployment.image_id, approved, &engine).await
}
