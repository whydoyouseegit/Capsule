use crate::store::{self, Instance, Status, Store, now};
use anyhow::{Context, Result, bail, ensure};
use capsule_detect::env::{Values, Variables, missing};
use capsule_runtime::{Engine, check_port};
use uuid::Uuid;

tokio::task_local! {pub static CANCEL: tokio_util::sync::CancellationToken;}
async fn interrupted() -> std::io::Result<()> {
    let token = CANCEL.try_with(Clone::clone).unwrap_or_default();
    tokio::select! {r=tokio::signal::ctrl_c()=>r, _=token.cancelled()=>Ok(())}
}

pub enum Action {
    Start,
    Stop,
    Restart,
    Remove,
    Purge(Vec<String>),
}

pub async fn change(
    store: &Store,
    engine: &Engine,
    name: &str,
    action: Action,
) -> Result<Instance> {
    change_owned(store, engine, name, action, None).await
}

/// A foreground controller must never affect a replacement that reused the name.
pub async fn change_owned(
    store: &Store,
    engine: &Engine,
    name: &str,
    action: Action,
    expected: Option<&str>,
) -> Result<Instance> {
    let _lock = store.lock(name)?;
    let mut i = store.get(name)?;
    ensure!(
        expected.is_none_or(|id| id == i.deployment.id),
        "The instance has changed. Check capsule list"
    );
    let d = &i.deployment;
    if let Action::Purge(approved) = &action {
        let registered: Vec<_> = d.services.iter().filter_map(|s| s.volume.clone()).collect();
        ensure!(
            registered == *approved,
            "The registered volumes changed after confirmation. Review the current instance"
        );
    }
    if matches!(action, Action::Remove | Action::Purge(_)) {
        i.status = Status::Removing;
        store.save(&i)?;
        // Give a healthy service a chance to flush pending work before removal.
        // Partial deployments have no complete pair and are cleaned by label.
        if !d.container_id.is_empty()
            && !d.relay_id.is_empty()
            && engine.running(d).await.is_ok_and(|running| running)
        {
            engine.stop(d).await?;
        }
        engine.cleanup(d, true).await?;
        for s in &d.services {
            if matches!(action, Action::Purge(_)) {
                engine.remove_service(d, s, true).await?;
            } else {
                store.retain(name, s)?;
            }
            if i.persisted && (s.volume.is_none() || matches!(action, Action::Purge(_))) {
                crate::services::forget_credentials(s)?;
            }
        }
        if i.persisted {
            store::erase(&d.operation, &i.keys)?;
        }
        store.forget(&i)?;
        return Ok(i);
    }
    let running = engine.running(d).await?;
    if matches!(action, Action::Stop | Action::Restart) {
        engine.stop(d).await?;
        for s in d.services.iter().rev() {
            engine.service_stop(d, s).await?;
        }
        i.status = Status::Stopped;
        store.save(&i)?;
        if matches!(action, Action::Stop) {
            return Ok(i);
        }
    } else if running {
        for s in &d.services {
            engine.service_start(d, s).await?;
        }
        i.status = Status::Running;
        store.save(&i)?;
        return Ok(i);
    }
    check_port(d.external_port)?;
    i.status = Status::Starting;
    store.save(&i)?;
    let res = tokio::select! {
        signal=interrupted()=>{signal?; Err(anyhow::anyhow!("Interrupted by Ctrl+C"))},
        r=async{for s in &d.services{engine.service_start(d,s).await?;}engine.start(d).await?;engine.ready(d).await}=>r,
    };
    if let Err(e) = res {
        let stopped = engine.stop(d).await;
        i.status = Status::Failed;
        store.save(&i)?;
        stopped.context("Start failed and the container could not be stopped")?;
        return Err(e);
    }
    i.status = Status::Running;
    i.started_at = Some(now());
    store.save(&i)?;
    Ok(i)
}

pub async fn replace_environment(
    store: &Store,
    engine: &Engine,
    old: &Instance,
    variables: Variables,
    values: &Values,
    temporary: bool,
) -> Result<Instance> {
    let _lock = store.lock(&old.name)?;
    replace_locked(store, engine, old, variables, values, temporary).await
}
async fn replace_locked(
    store: &Store,
    engine: &Engine,
    old: &Instance,
    variables: Variables,
    values: &Values,
    temporary: bool,
) -> Result<Instance> {
    ensure!(
        old.deployment.operation == store.get(&old.name)?.deployment.operation,
        "Instance changed while editing. Run the command again"
    );
    let missing = missing(&variables, values);
    ensure!(
        missing.is_empty(),
        "Missing required variables {}. Use capsule env edit",
        missing.join(", ")
    );
    engine.verify(&old.deployment).await?;
    let running = engine.running(&old.deployment).await?;
    let cmd = engine.existing_command(&old.deployment).await?;
    for s in &old.deployment.services {
        for k in s.bindings.keys() {
            ensure!(
                values.contains_key(k),
                "Cannot clear a managed variable. Remove the service first"
            );
        }
    }
    let mut new = old.clone();
    new.deployment.temporary_env = temporary;
    new.keys = values.keys().cloned().collect();
    new.environment = variables;
    new.deployment.operation = Uuid::new_v4().to_string();
    new.deployment
        .network_operation
        .get_or_insert_with(|| old.deployment.operation.clone());
    new.deployment.container_id.clear();
    new.deployment.relay_id.clear();
    let temp = tempfile::tempdir()?;
    new.persisted = !temporary && !new.keys.is_empty();
    if new.persisted {
        store::save_values(&new.deployment.operation, values)?;
    }
    let mut stopped = false;
    let replace = async {
        let d = &mut new.deployment;
        let relay = engine.prepare(d, temp.path()).await?;
        engine.create(d, cmd, values, &relay).await?;
        if running {
            stopped = true;
            engine.stop(&old.deployment).await?;
            engine.start(d).await?;
            engine.ready(d).await?;
            new.status = Status::Running;
            new.started_at = Some(now());
        } else {
            new.status = Status::Stopped;
            new.started_at = None;
        }
        store.save(&new)
    };
    let result = tokio::select! {
        signal=interrupted() => { signal?; Err(anyhow::anyhow!("Interrupted by Ctrl+C")) },
        result = replace => result,
    };
    if let Err(e) = result {
        let cleanup = engine.cleanup(&new.deployment, false).await;
        let restored = if stopped {
            engine.start(&old.deployment).await
        } else {
            Ok(())
        };
        if new.persisted {
            store::erase(&new.deployment.operation, &new.keys)?;
        }
        restored.context("Could not restore the previous container. Retry capsule start")?;
        cleanup.context("The replacement failed and cleanup was incomplete")?;
        bail!("{e}. Original configuration retained");
    }
    engine
        .cleanup(&old.deployment, false)
        .await
        .context("Changes saved. Could not retire the previous container")?;
    if old.persisted {
        store::erase(&old.deployment.operation, &old.keys)?;
    }
    Ok(new)
}

pub async fn edit_service(
    store: &Store,
    engine: &Engine,
    name: &str,
    spec: capsule_services::Service,
    add: bool,
) -> Result<Instance> {
    edit_service_owned(store, engine, name, spec, add, None).await
}
pub async fn edit_service_owned(
    store: &Store,
    engine: &Engine,
    name: &str,
    spec: capsule_services::Service,
    add: bool,
    operation: Option<&str>,
) -> Result<Instance> {
    let _lock = store.lock(name)?;
    let mut old = store.get(name)?;
    ensure!(
        operation.is_none_or(|id| id == old.deployment.operation),
        "Deployment changed since review"
    );
    let mut variables = old.environment.clone();
    let mut values = crate::store::load_values(&old, engine).await?;
    let temporary = old.deployment.temporary_env || !old.persisted && !old.keys.is_empty();
    let index = old
        .deployment
        .services
        .iter()
        .position(|v| v.spec.kind == spec.kind);
    if add {
        ensure!(index.is_none(), "Service already exists");
        ensure!(
            old.deployment
                .services
                .iter()
                .all(|v| v.spec.kind.cache() != spec.kind.cache()),
            "Another service uses the same bindings"
        );
        let mut plan = crate::services::bind(spec, &mut variables, &mut values, true)?;
        let config = tempfile::tempdir()?;
        if !temporary {
            crate::store::save_values(&plan.service.operation, &plan.credentials)?;
        }
        let result = async {
            engine
                .provision(&old.deployment, &mut plan.service, plan.env, config.path())
                .await?;
            old.deployment.services.push(plan.service.clone());
            replace_locked(store, engine, &old, variables, &values, temporary).await
        }
        .await;
        if result.is_err() {
            engine
                .remove_service(&old.deployment, &plan.service, false)
                .await?;
            if plan.service.volume.is_some() && !plan.service.container_id.is_empty() {
                store.retain(name, &plan.service)?;
            } else if !temporary {
                crate::services::forget_credentials(&plan.service)?;
            }
        }
        result
    } else {
        let service = old
            .deployment
            .services
            .remove(index.context("Service not found")?);
        for key in service.bindings.keys() {
            values.remove(key);
            if let Some(v) = variables.get_mut(key) {
                v.from = None;
                v.state = "Missing".into();
                v.sources.retain(|s| !s.starts_with("Managed "));
            }
        }
        let new = replace_locked(store, engine, &old, variables, &values, temporary).await?;
        engine
            .remove_service(&old.deployment, &service, false)
            .await?;
        store.retain(name, &service)?;
        if service.volume.is_none() && !temporary {
            crate::services::forget_credentials(&service)?;
        }
        Ok(new)
    }
}
