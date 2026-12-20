use super::*;
use capsule_core::store::{self, Store};
use capsule_runtime::observe::ContainerEvent;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use sysinfo::{DiskRefreshKind, Disks, System};
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::{MissedTickBehavior, interval, timeout},
};
use tokio_util::sync::CancellationToken;

const SAMPLE: Duration = Duration::from_secs(1);
const RECONNECT: Duration = Duration::from_secs(5);
const DISK_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Registry {
    system: System,
    previous: Option<Instant>,
    disk: Option<(Instant, Option<u64>)>,
    store: Option<Store>,
}

impl Registry {
    fn read(mut self) -> (Self, Host, anyhow::Result<Vec<Instance>>) {
        let now = Instant::now();
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        let cores = self.system.cpus().len();
        let cpu = self
            .previous
            .filter(|t| t.elapsed() >= sysinfo::MINIMUM_CPU_UPDATE_INTERVAL && cores > 0)
            .map(|_| f64::from(self.system.global_cpu_usage()))
            .filter(|v| v.is_finite());
        self.previous = Some(now);
        if self.disk.is_none_or(|(t, _)| t.elapsed() >= DISK_INTERVAL) {
            let available = store::root().ok().and_then(|path| {
                let disks = Disks::new_with_refreshed_list_specifics(
                    DiskRefreshKind::nothing().with_storage(),
                );
                disks
                    .list()
                    .iter()
                    .filter(|d| path.starts_with(d.mount_point()) && d.total_space() > 0)
                    .max_by_key(|d| d.mount_point().components().count())
                    .map(|d| d.available_space())
            });
            self.disk = Some((now, available));
        }
        let total = self.system.total_memory();
        let host = Host {
            cpu,
            cores,
            memory: (total > 0).then(|| self.system.used_memory()),
            memory_total: (total > 0).then_some(total),
            disk_available: self.disk.and_then(|(_, v)| v),
        };
        let rows = if let Some(store) = &self.store {
            store.all()
        } else {
            Store::open().and_then(|store| {
                let rows = store.all();
                self.store = Some(store);
                rows
            })
        };
        (self, host, rows)
    }
}

#[derive(Default)]
struct Storage {
    values: HashMap<String, (Instant, Option<u64>)>,
    jobs: JoinSet<(String, Option<u64>)>,
}

impl Storage {
    fn refresh(&mut self, engine: &Engine, snapshot: &mut Snapshot) {
        while let Some(Ok((id, bytes))) = self.jobs.try_join_next() {
            self.values.insert(id, (Instant::now(), bytes));
        }
        let mut active = HashSet::new();
        for app in &snapshot.instances {
            for service in &app.deployment.services {
                let key = (app.name.clone(), service.spec.kind.name().to_owned());
                let Some(row) = snapshot.services.get_mut(&key) else {
                    continue;
                };
                if row.status != Status::Running {
                    continue;
                }
                let id = &service.container_id;
                active.insert(id.as_str());
                if let Some((at, value)) = self.values.get(id) {
                    row.storage = *value;
                    if at.elapsed() < DISK_INTERVAL {
                        continue;
                    }
                }
                if self.jobs.len() >= 3 {
                    continue;
                }
                self.values
                    .insert(id.clone(), (Instant::now(), row.storage));
                let (engine, d, s) = (engine.clone(), app.deployment.clone(), service.clone());
                self.jobs.spawn(async move {
                    let bytes = timeout(Duration::from_secs(5), engine.storage_bytes(&d, &s))
                        .await
                        .ok()
                        .and_then(Result::ok);
                    (s.container_id, bytes)
                });
            }
        }
        self.values.retain(|id, _| active.contains(id.as_str()));
    }
}

// Observe only IDs in the user's registry. The Docker layer also checks labels.
// Keep a small number of simultaneous requests even in a large workspace.
async fn sample(engine: &Engine, snapshot: &mut Snapshot, baseline: &mut HashMap<String, Sample>) {
    let mut jobs = JoinSet::new();
    let mut next = HashMap::new();
    let mut ids = Vec::new();
    for (app, i) in snapshot.instances.iter().enumerate() {
        if !i.deployment.container_id.is_empty() && !i.deployment.relay_id.is_empty() {
            ids.push((app, None))
        }
        for (index, s) in i.deployment.services.iter().enumerate() {
            if !s.container_id.is_empty() {
                ids.push((app, Some(index)))
            }
        }
    }
    let mut pending = ids.into_iter();
    let mut queued = pending.next();
    let _ = timeout(Duration::from_millis(900), async {
        loop {
            while jobs.len() < 16 {
                let Some((app, service)) = queued.take() else {
                    break;
                };
                let d = snapshot.instances[app].deployment.clone();
                let engine = engine.clone();
                jobs.spawn(async move {
                    let result = engine.observe(&d, service.map(|i| &d.services[i])).await;
                    (app, service, result, Instant::now())
                });
                queued = pending.next();
            }
            let Some(job) = jobs.join_next().await else {
                break;
            };
            let Ok((app, service, result, at)) = job else {
                continue;
            };
            let instance = &mut snapshot.instances[app];
            let d = &instance.deployment;
            let id = service.map_or(&d.container_id, |s| &d.services[s].container_id);
            let metrics = match result {
                Ok(obs) => {
                    let (metrics, sample) =
                        Metrics::measure(obs, baseline.get(id), at, store::now());
                    if let Some(sample) = sample {
                        next.insert(id.clone(), sample);
                    }
                    metrics
                }
                Err(_) => Metrics::default(),
            };
            if let Some(index) = service {
                let name = d.services[index].spec.kind.name();
                snapshot
                    .services
                    .insert((instance.name.clone(), name.into()), metrics);
            } else {
                instance.status = metrics.status;
                snapshot.apps.insert(instance.name.clone(), metrics);
            }
        }
    })
    .await;
    *baseline = next;
    snapshot.total = Metrics::aggregate(snapshot);
}

fn tracked_event(instances: &[Instance], event: ContainerEvent) -> Option<Event> {
    let app = instances
        .iter()
        .find(|i| i.deployment.id == event.instance_id)?;
    let d = &app.deployment;
    let source = if event.operation == d.operation && d.container_id == event.container_id {
        "app"
    } else if event.operation == d.operation && d.relay_id == event.container_id {
        "relay"
    } else {
        d.services
            .iter()
            .find(|service| {
                service.container_id == event.container_id && service.operation == event.operation
            })?
            .spec
            .kind
            .name()
    };
    Some(Event {
        time: event.time,
        instance: app.name.clone(),
        source: source.into(),
        action: event.action,
    })
}

#[derive(Default)]
struct Connection {
    engine: Option<Engine>,
    connect: JoinSet<anyhow::Result<Engine>>,
    listen: JoinSet<anyhow::Result<()>>,
    next_try: Option<Instant>,
    next_listen: Option<Instant>,
}
impl Connection {
    async fn update(&mut self, sink: &mpsc::Sender<ContainerEvent>) {
        if let Some(result) = self.connect.try_join_next() {
            self.engine = result.ok().and_then(Result::ok);
            self.next_try = Some(Instant::now() + RECONNECT);
        }
        if let Some(engine) = &self.engine
            && !matches!(
                timeout(Duration::from_millis(700), engine.check_connection()).await,
                Ok(Ok(()))
            )
        {
            self.engine = None;
            self.listen.abort_all();
            self.next_try = Some(Instant::now() + RECONNECT);
        }
        if self.engine.is_none()
            && self.connect.is_empty()
            && self.next_try.is_none_or(|t| t <= Instant::now())
        {
            self.connect.spawn(Engine::connect());
        }
        if self.listen.try_join_next().is_some() {
            self.next_listen = Some(Instant::now() + RECONNECT);
        }
        if self.listen.is_empty()
            && let Some(engine) = self.engine.clone()
            && self.next_listen.is_none_or(|t| t <= Instant::now())
        {
            let sink = sink.clone();
            self.listen
                .spawn(async move { engine.follow_events(sink).await });
        }
    }
}

async fn monitor(sender: &watch::Sender<Arc<Snapshot>>, rate: Duration) {
    let (events, mut pending) = mpsc::channel(128);
    let mut connection = Connection::default();
    let mut baseline = HashMap::new();
    let mut storage = Storage::default();
    let mut registry = Registry::default();
    let mut ticks = interval(rate.clamp(Duration::from_millis(500), Duration::from_secs(10)));
    ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        ticks.tick().await;
        let local = tokio::task::spawn_blocking(move || registry.read());
        connection.update(&events).await;
        let Ok((next, host, rows)) = local.await else {
            return;
        };
        registry = next;
        let mut snap = Snapshot {
            host,
            engine: connection.engine.clone(),
            sampled: Some(Instant::now()),
            events: sender.borrow().events.clone(),
            ..Snapshot::default()
        };
        match rows {
            Ok(rows) => snap.instances = rows,
            Err(_) => {
                snap.instances = sender.borrow().instances.clone();
                snap.error = Some("Local registry unavailable. Last known entries shown.".into());
            }
        }
        for app in &mut snap.instances {
            if snap.engine.is_none()
                || !matches!(
                    app.status,
                    Status::Analyzing
                        | Status::Building
                        | Status::Starting
                        | Status::Removing
                        | Status::Created
                )
            {
                app.status = Status::Unknown;
            }
        }
        if let Some(engine) = &connection.engine {
            sample(engine, &mut snap, &mut baseline).await;
            storage.refresh(engine, &mut snap);
        } else {
            baseline.clear();
            storage = Storage::default();
            if snap.error.is_none() {
                snap.error = Some(
                    if connection.connect.is_empty() {
                        "Docker unavailable. See cap doctor."
                    } else {
                        "Connecting to Docker..."
                    }
                    .into(),
                );
            }
        }
        for _ in 0..128 {
            let Ok(event) = pending.try_recv() else { break };
            if let Some(row) = tracked_event(&snap.instances, event) {
                snap.events.push(row)
            }
        }
        snap.events.drain(..snap.events.len().saturating_sub(100));
        if sender.send(Arc::new(snap)).is_err() {
            return;
        }
    }
}

/// A slow consumer sees only the latest snapshot. Cancelling or dropping every
/// receiver drops the event connection and outstanding Docker operations.
pub fn start(cancel: CancellationToken) -> watch::Receiver<Arc<Snapshot>> {
    start_with_interval(cancel, SAMPLE)
}

pub fn start_with_interval(
    cancel: CancellationToken,
    rate: Duration,
) -> watch::Receiver<Arc<Snapshot>> {
    let (tx, rx) = watch::channel(Arc::new(Snapshot::default()));
    tokio::spawn(async move {
        tokio::select! {
            _=cancel.cancelled()=>(),
            _=tx.closed()=>(),
            _=monitor(&tx,rate)=>(),
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_metrics_and_registry_need_no_daemon() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let registry = Registry {
            store: Some(Store::at(directory.path().to_owned())?),
            ..Registry::default()
        };
        let (_, host, instances) = registry.read();
        assert!(instances?.is_empty());
        assert!(host.cpu.is_none());
        if let Some((used, total)) = host.memory.zip(host.memory_total) {
            assert!(used <= total && total > 0);
        }
        Ok(())
    }

    #[test]
    fn only_current_instances_and_operations_contribute_events() -> anyhow::Result<()> {
        let app: Instance = serde_json::from_value(serde_json::json!({
            "name":"demo", "origin":{"source":".","path":"."},
            "runtime":"node","created_at":100,"status":"RUNNING",
            "environment":{},"keys":[],"persisted":false,"url":"http://localhost:3000",
            "deployment":{"id":"instance","operation":"launch","container_id":"app-id",
                "relay_id":"relay-id","network_id":"network","image_id":"image","image_owned":true,
                "limits":{"memory":1073741824,"cpu":1.0,"pids":256},
                "internal_port":3000,"external_port":3000}
        }))?;
        let instances = [app];
        let check = |id: &str, op: &str| {
            tracked_event(
                &instances,
                ContainerEvent {
                    container_id: id.into(),
                    operation: op.into(),
                    instance_id: "instance".into(),
                    action: "die".into(),
                    time: 123,
                },
            )
        };
        assert!(check("stranger", "launch").is_none());
        assert!(check("app-id", "previous").is_none());
        assert_eq!(
            check("app-id", "launch").map(|v| v.source),
            Some("app".into())
        );
        Ok(())
    }
}
