//! Ownership-checked, read-only Docker telemetry. Only safe projections of
//! inspect responses and Docker events may cross the API boundary.
use super::*;
use capsule_services::Managed;
use futures_util::StreamExt;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::sync::mpsc;

mod stream;
pub use stream::LogLine;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Running,
    Stopped,
    Starting,
    Failed,
    Unknown,
}

/// All counters are cumulative. Absent fields are not zeroes.
#[derive(Clone, Debug, Default)]
pub struct Counters {
    pub cpu_ns: Option<u64>,
    pub system_cpu_ns: Option<u64>,
    pub cores: Option<u32>,
    pub memory: Option<u64>,
    pub rx: Option<u64>,
    pub tx: Option<u64>,
    pub read: Option<u64>,
    pub write: Option<u64>,
    pub pids: Option<u64>,
}

/// Linux Docker reports working set usage net of inactive file cache.
/// Cgroup v1 and v2 have different cache field names.
fn working_set(m: &ContainerMemoryStats) -> Option<u64> {
    let usage = m.usage?;
    let inactive = m
        .stats
        .as_ref()
        .and_then(|s| {
            s.get("total_inactive_file")
                .or_else(|| s.get("inactive_file"))
        })
        .copied();
    inactive
        .filter(|v| *v <= usage)
        .map(|v| usage - v)
        .or(Some(usage))
}

impl From<ContainerStatsResponse> for Counters {
    fn from(stats: ContainerStatsResponse) -> Self {
        let cpu = stats.cpu_stats.unwrap_or_default();
        let cores = cpu.online_cpus.filter(|v| *v > 0).or_else(|| {
            u32::try_from(cpu.cpu_usage.as_ref()?.percpu_usage.as_ref()?.len())
                .ok()
                .filter(|n| *n > 0)
        });
        let network = |rx: bool| -> Option<u64> {
            let net = stats.networks.as_ref()?;
            if net.is_empty() {
                return None;
            }
            net.values().try_fold(0_u64, |sum, n| {
                sum.checked_add(if rx { n.rx_bytes? } else { n.tx_bytes? })
            })
        };
        let disk = |op: &str| -> Option<u64> {
            let io = stats
                .blkio_stats
                .as_ref()?
                .io_service_bytes_recursive
                .as_ref()?;
            let mut matching = io.iter().filter(|row| {
                row.op
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(op))
            });
            let first = matching.next()?.value?;
            matching.try_fold(first, |sum, row| sum.checked_add(row.value?))
        };
        Self {
            cores,
            cpu_ns: cpu.cpu_usage.and_then(|c| c.total_usage),
            system_cpu_ns: cpu.system_cpu_usage,
            memory: stats.memory_stats.as_ref().and_then(working_set),
            rx: network(true),
            tx: network(false),
            read: disk("read"),
            write: disk("write"),
            pids: stats.pids_stats.and_then(|p| p.current),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Observation {
    pub phase: Phase,
    pub health: Option<String>,
    pub started: Option<u64>,
    pub cpu_limit: Option<f64>,
    pub memory_limit: Option<u64>,
    pub counters: Option<Counters>,
}

#[derive(Debug)]
pub struct ContainerEvent {
    pub instance_id: String,
    pub container_id: String,
    pub operation: String,
    pub time: u64,
    pub action: String,
}

fn unix_time(raw: &str) -> Option<u64> {
    let time = OffsetDateTime::parse(raw, &Rfc3339).ok()?.unix_timestamp();
    u64::try_from(time).ok()
}

// Do not forward arbitrary daemon actions. In particular exec events can
// contain the complete command including arguments and credentials.
fn event(raw: EventMessage) -> Option<ContainerEvent> {
    let action = raw.action?;
    if !matches!(
        action.as_str(),
        "create"
            | "start"
            | "restart"
            | "stop"
            | "kill"
            | "die"
            | "destroy"
            | "oom"
            | "pause"
            | "unpause"
            | "health_status: healthy"
            | "health_status: unhealthy"
            | "health_status: starting"
    ) {
        return None;
    }
    let actor = raw.actor?;
    let labels = actor.attributes?;
    Some(ContainerEvent {
        instance_id: labels.get(OWNER)?.to_owned(),
        operation: labels.get(OP)?.to_owned(),
        container_id: actor.id?,
        time: u64::try_from(raw.time?).ok()?,
        action,
    })
}

fn phase(s: &ContainerState) -> Phase {
    use ContainerStateStatusEnum::*;
    match s.status.as_ref() {
        Some(RUNNING) => Phase::Running,
        Some(CREATED | RESTARTING) => Phase::Starting,
        Some(DEAD) => Phase::Failed,
        Some(EXITED)
            if s.oom_killed == Some(true)
                || matches!(s.exit_code,Some(v) if !matches!(v,0|143)) =>
        {
            Phase::Failed
        }
        Some(EXITED | PAUSED) => Phase::Stopped,
        _ => Phase::Unknown,
    }
}

impl Engine {
    /// Dashboard connection check without invoking the Docker CLI.
    pub async fn check_connection(&self) -> Result<()> {
        self.docker.ping().await?;
        Ok(())
    }

    // Require both an exact container id and matching deployment labels.
    async fn watched(
        &self,
        d: &Deployment,
        service: Option<&Managed>,
    ) -> Result<ContainerInspectResponse> {
        let id = service.map_or(&d.container_id, |s| &s.container_id);
        ensure!(!id.is_empty(), "No container has been created");
        let info = self.docker.inspect_container(id, None).await?;
        ensure!(
            info.id.as_ref() == Some(id),
            Policy("a changed container ID".into())
        );
        let labels = info
            .config
            .as_ref()
            .and_then(|c| c.labels.as_ref())
            .context("Missing Capsule labels")?;
        if let Some(s) = service {
            ensure!(
                labels.get(OWNER) == Some(&d.id)
                    && labels.get(OP) == Some(&s.operation)
                    && labels.get("io.capsule.service").map(String::as_str)
                        == Some(s.spec.kind.name()),
                Policy("a service with mismatched ownership".into())
            );
        } else {
            d.check(Some(labels))?;
            ensure!(
                !labels.contains_key("io.capsule.service"),
                Policy("a service in place of an application".into())
            );
        }
        Ok(info)
    }

    pub async fn observe(&self, d: &Deployment, service: Option<&Managed>) -> Result<Observation> {
        let info = self.watched(d, service).await?;
        let state = info.state.context("Missing container state")?;
        let mut phase_now = phase(&state);
        if service.is_none() && phase_now == Phase::Running {
            let relay = self
                .owned(d, &d.relay_id)
                .await?
                .context("Relay is missing")?;
            ensure!(
                relay.id.as_ref() == Some(&d.relay_id),
                Policy("a changed relay ID".into())
            );
            if relay.state.as_ref().map(phase) != Some(Phase::Running) {
                phase_now = Phase::Failed;
            }
        }
        let host = info.host_config.unwrap_or_default();
        let counters = if phase_now == Phase::Running {
            let options = StatsOptionsBuilder::default()
                .stream(false)
                .one_shot(true)
                .build();
            let id = info.id.context("Missing container identity")?;
            let mut stream = self.docker.stats(&id, Some(options));
            match timeout(Duration::from_millis(650), stream.next()).await {
                Ok(Some(Ok(stats))) if stats.id.as_ref().is_none_or(|s| s == &id) => {
                    Some(stats.into())
                }
                _ => None,
            }
        } else {
            None
        };
        Ok(Observation {
            phase: phase_now,
            health: state
                .health
                .and_then(|h| h.status)
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty() && s != "none"),
            started: state.started_at.as_deref().and_then(unix_time),
            cpu_limit: host.nano_cpus.filter(|n| *n > 0).map(|n| n as f64 / 1e9),
            memory_limit: host
                .memory
                .filter(|n| *n > 0)
                .and_then(|n| u64::try_from(n).ok()),
            counters,
        })
    }

    pub async fn follow_events(&self, sink: mpsc::Sender<ContainerEvent>) -> Result<()> {
        let filters = HashMap::from([("type", vec!["container"]), ("label", vec![OWNER])]);
        let options = EventsOptionsBuilder::default().filters(&filters).build();
        let mut stream = self.docker.events(Some(options));
        while let Some(row) = stream.next().await {
            if let Some(e) = event(row?)
                && sink.send(e).await.is_err()
            {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn counters_use_cgroup_and_interface_totals() -> Result<()> {
        let sample: ContainerStatsResponse = serde_json::from_value(json!({
            "cpu_stats":{"cpu_usage":{"total_usage":76,"percpu_usage":[20,56]},"system_cpu_usage":330},
            "memory_stats":{"usage":2000,"stats":{"inactive_file":250}},
            "networks":{"eth0":{"rx_bytes":5,"tx_bytes":7},"eth1":{"rx_bytes":8,"tx_bytes":99}},
            "blkio_stats":{"io_service_bytes_recursive":[{"op":"Read","value":70},{"op":"Read","value":5},{"op":"Write","value":19},{"op":"Total","value":94}]},
            "pids_stats":{"current":3}
        }))?;
        let c = Counters::from(sample);
        assert_eq!(
            (c.cpu_ns, c.system_cpu_ns, c.cores),
            (Some(76), Some(330), Some(2))
        );
        assert_eq!((c.rx, c.tx, c.memory), (Some(13), Some(106), Some(1750)));
        assert_eq!((c.read, c.write, c.pids), (Some(75), Some(19), Some(3)));
        let omitted = Counters::from(ContainerStatsResponse::default());
        assert_eq!(
            (omitted.rx, omitted.memory, omitted.read),
            (None, None, None)
        );
        Ok(())
    }
    #[test]
    fn events_are_allowlisted_and_require_labels() -> Result<()> {
        let make = |action: &str| {
            serde_json::from_value::<EventMessage>(
                json!({"Action":action,"time":100,"Actor":{"ID":"c","Attributes":{OWNER:"i",OP:"o"}}}),
            )
        };
        assert!(event(make("exec_start: do not show")?).is_none());
        assert_eq!(
            event(make("start")?).map(|e| e.instance_id),
            Some("i".into())
        );
        assert!(event(EventMessage::default()).is_none());
        assert_eq!(unix_time("1970-01-01T00:01:00Z"), Some(60));
        Ok(())
    }
}
