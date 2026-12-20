use super::*;
use args::ServiceAction::*;
use capsule_services::{Managed, Service};
async fn row(ui: &Ui, e: &Engine, i: &Instance, s: &Managed) -> Result<Value> {
    let p = s.spec.kind.provider();
    let status = e.service_state(&i.deployment, s).await?;
    let bytes = if status == "Running" {
        e.storage_bytes(&i.deployment, s).await.ok()
    } else {
        None
    };
    let size = bytes.map_or_else(
        || "-".into(),
        |n| {
            if n > 1 << 20 {
                format!("{:.1} MiB", n as f64 / 1048576.0)
            } else {
                format!("{} KiB", n / 1024)
            }
        },
    );
    if ui.width < 63 {
        ui.field(&i.name, &format!("{} {} {status}", p.title, s.spec.version));
    } else {
        ui.field(
            &i.name,
            &format!(
                "{:<11} {:<6} {status:<9} {:<6} {size}",
                p.title, s.spec.version, p.port
            ),
        );
    }
    Ok(
        json!({"instance":i.name,"service":p.name,"version":s.spec.version,"status":status,"port":p.port,"storage_bytes":bytes,"volume":s.volume,"container_id":s.container_id,"database":s.spec.database}),
    )
}
pub async fn list(ui: &Ui, instance: Option<String>) -> Result<(Value, bool)> {
    let store = Store::open()?;
    let items = if let Some(name) = instance {
        vec![store.get(&name)?]
    } else {
        store.all()?
    };
    let mut rows = vec![];
    if items.iter().any(|i| !i.deployment.services.is_empty()) {
        let e = Engine::connect().await?;
        ui.field(
            "INSTANCE",
            if ui.width >= 63 {
                "SERVICE     VERSION STATUS    PORT   STORAGE"
            } else {
                "SERVICE  STATUS"
            },
        );
        for i in &items {
            for s in &i.deployment.services {
                rows.push(row(ui, &e, i, s).await?);
            }
        }
    } else {
        ui.message("No managed services");
    }
    ok(rows)
}
pub async fn service(ui: &Ui, action: args::ServiceAction, offline: bool) -> Result<(Value, bool)> {
    let t = match &action {
        List { instance } => return list(ui, instance.clone()).await,
        Start(t) | Stop(t) | Status(t) | Restart(t) | Logs(t) | Connect(t) | Shell(t) | Add(t)
        | Remove(t) => t,
    };
    let spec = Service::parse(&t.service, &t.name)?;
    let store = Store::open()?;
    let e = Engine::connect().await?.offline(offline);
    if matches!(action, Add(_) | Remove(_)) {
        let add = matches!(action, Add(_));
        ensure!(
            ui.yes || ui.confirm(if add {
                "Create service and replace the application container?"
            } else {
                "Remove service, preserve persistent data and replace the application container?"
            })?,
            "Change cancelled"
        );
        let i = management::edit_service(&store, &e, &t.name, spec, add).await?;
        ui.instance(&i);
        return ok(i);
    }
    let _lock = store.lock(&t.name)?;
    let i = store.get(&t.name)?;
    let d = &i.deployment;
    let s = d
        .services
        .iter()
        .find(|v| v.spec.kind == spec.kind)
        .context("Service not found. Run cap services")?;
    match action {
        Start(_) => e.service_start(d, s).await?,
        Stop(_) => e.service_stop(d, s).await?,
        Restart(_) => {
            e.service_stop(d, s).await?;
            e.service_start(d, s).await?;
        }
        Logs(_) => {
            let logs = e.service_logs(d, s).await?;
            if !ui.json {
                println!("{logs}");
            }
            return ok(json!({"logs":logs}));
        }
        Connect(_) | Shell(_) => {
            let connect = matches!(action, Connect(_));
            let cmd = format!(
                "cap service {} {} {}",
                if connect { "connect" } else { "shell" },
                i.name,
                s.spec.kind.name()
            );
            if ui.interactive {
                e.service_console(d, s, connect).await?;
            } else {
                ui.field("Run in a TTY", &cmd);
            }
            return ok(json!({"interactive":ui.interactive,"command":cmd}));
        }
        _ => (),
    }
    ok(row(ui, &e, &i, s).await?)
}
pub async fn migrate(ui: &Ui, instance: String, name: Option<String>) -> Result<(Value, bool)> {
    let status = instance == "status" && name.is_some();
    ensure!(
        status || name.is_none(),
        "Use cap migrate status NAME or cap migrate NAME"
    );
    let name = name.unwrap_or(instance);
    let store = Store::open()?;
    let _lock = store.lock(&name)?;
    let mut i = store.get(&name)?;
    if status {
        let d = &i.deployment;
        ui.field(
            "Last attempt",
            d.migration_status.as_deref().unwrap_or("Never"),
        );
        return ok(json!({"migration":d.migration,"last_attempt":d.migration_status}));
    }
    let e = Engine::connect().await?;
    let env = store::load_values(&i, &e).await?;
    ensure!(
        ui.migrate(&i.deployment)?,
        "Migration requires interactive confirmation. Use --migrate during launch for automation"
    );
    i.deployment.migration_status = Some("Running".into());
    store.save(&i)?;
    let result = e.migrate(&i.deployment, &env).await;
    i.deployment.migration_status = Some(if result.is_ok() { "Applied" } else { "Failed" }.into());
    store.save(&i)?;
    result?;
    ui.field("Migration", "Applied");
    ok(i.deployment.migration_status)
}
pub fn explain(ui: &Ui, code: &str) -> Result<(Value, bool)> {
    let (reason, fix) = match code {
        "E_INPUT" => (
            "Invalid arguments or conflicting options",
            "Check cap --help and cap run --help",
        ),
        "E_SOURCE" => (
            "Invalid path, revision or repository",
            "Use a local directory or public owner/repo",
        ),
        "E_SNAPSHOT" => (
            "Snapshot, Git or cache error",
            "Check the branch, file permissions and connectivity. Try --fresh",
        ),
        "E_DETECT" => (
            "Ambiguous stack or invalid configuration",
            "Inspect with --verbose and check capsule.yaml",
        ),
        "E_DOCKER" => (
            "Local Linux Docker Engine unavailable",
            "Run cap doctor and docker version",
        ),
        "E_ENV" => (
            "Missing variables, conflicting bindings or locked keyring",
            "Check cap env validate and --env-file",
        ),
        "E_CONFIRM" => (
            "Missing launch approval",
            "Review the plan before passing --yes",
        ),
        "E_POLICY" => (
            "Resource or configuration violates isolation",
            "Review SECURITY.md and remove unsafe options",
        ),
        "E_PORT" => ("Port already bound", "Select a free --port"),
        "E_BUILD" => (
            "Could not build the image",
            "Review the Dockerfile and locked dependencies",
        ),
        "E_READY" => ("HTTP probe failed", "Check port, healthcheck and cap logs"),
        "E_CANCELLED" | "E_INTERRUPTED" => {
            ("Operation cancelled", "Inspect cap ls before retrying")
        }
        "E_AI" => (
            "AI access, budget or response validation failed",
            "Check cap ai status, model settings and disclosure permission",
        ),
        "E_PATCH" => (
            "Patch validation or transaction failed",
            "Review the diff, permissions and current source fingerprint",
        ),
        "E_OPERATION" => ("Local operation failed", "Check cap doctor and cap ls"),
        "E_SERVICE" => (
            "Service refused startup or authentication",
            "Check cap service logs and disk space",
        ),
        "E_MIGRATION" => (
            "Migration failed or has no managed target",
            "Review the tool, target and migration status",
        ),
        _ => bail!("Unknown error code"),
    };
    ui.field(code, reason);
    ui.field("Resolution", fix);
    ok(json!({"code":code,"description":reason,"hint":fix}))
}
