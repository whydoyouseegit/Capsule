//! Background observations shared by all Command Center pages.
mod poll;
mod resources;
pub use poll::{start, start_with_interval};
pub use resources::Resources;

use capsule_core::store::{Instance, Status};
use capsule_runtime::{
    Engine,
    observe::{Counters, Observation, Phase},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Default, Clone, Copy)]
pub struct Host {
    pub cpu: Option<f64>,
    pub memory: Option<u64>,
    pub memory_total: Option<u64>,
    pub cores: usize,
    pub disk_available: Option<u64>,
}

#[derive(Clone)]
pub struct Event {
    pub time: u64,
    pub instance: String,
    pub source: String,
    pub action: String,
}

#[derive(Default, Clone)]
pub struct Snapshot {
    pub instances: Vec<Instance>,
    pub engine: Option<Engine>,
    pub error: Option<String>,
    pub apps: BTreeMap<String, Metrics>,
    pub services: BTreeMap<(String, String), Metrics>,
    pub host: Host,
    pub events: Vec<Event>,
    pub total: Metrics,
    pub sampled: Option<Instant>,
}

impl Snapshot {
    pub fn app(&self, name: &str) -> Option<&Metrics> {
        self.apps.get(name)
    }
    pub fn service(&self, name: &str, kind: &str) -> Option<&Metrics> {
        self.services.get(&(name.to_owned(), kind.to_owned()))
    }
}

#[derive(Debug, Clone)]
pub struct Metrics {
    pub status: Status,
    pub health: Option<String>,
    pub cpu: Option<f64>,
    pub memory: Option<u64>,
    pub rx: Option<f64>,
    pub tx: Option<f64>,
    pub disk_read: Option<f64>,
    pub disk_write: Option<f64>,
    pub pids: Option<u64>,
    /// Configured number of CPU cores, distinct from measured CPU percent.
    pub cpu_limit: Option<f64>,
    pub memory_limit: Option<u64>,
    pub uptime: Option<u64>,
    pub storage: Option<u64>,
}
impl Default for Metrics {
    fn default() -> Self {
        Self {
            status: Status::Unknown,
            health: None,
            cpu: None,
            memory: None,
            rx: None,
            tx: None,
            disk_read: None,
            disk_write: None,
            pids: None,
            cpu_limit: None,
            memory_limit: None,
            uptime: None,
            storage: None,
        }
    }
}

struct Sample {
    at: Instant,
    started: Option<u64>,
    counters: Counters,
}

fn rate(now: Option<u64>, then: Option<u64>, duration: Duration) -> Option<f64> {
    let delta = now?.checked_sub(then?)?;
    (!duration.is_zero()).then(|| delta as f64 / duration.as_secs_f64())
}

impl Metrics {
    fn measure(
        obs: Observation,
        last: Option<&Sample>,
        at: Instant,
        now: u64,
    ) -> (Self, Option<Sample>) {
        let status = match obs.phase {
            Phase::Running => Status::Running,
            Phase::Stopped => Status::Stopped,
            Phase::Starting => Status::Starting,
            Phase::Failed => Status::Failed,
            Phase::Unknown => Status::Unknown,
        };
        let mut current = Self {
            status,
            health: obs.health,
            cpu_limit: obs.cpu_limit,
            memory_limit: obs.memory_limit,
            ..Default::default()
        };
        if status != Status::Running {
            return (current, None);
        }
        current.uptime = obs.started.and_then(|started| now.checked_sub(started));
        let Some(c) = obs.counters else {
            return (current, None);
        };
        current.memory = c.memory;
        current.pids = c.pids;
        if let Some(last) = last.filter(|s| s.started == obs.started) {
            let t = at.saturating_duration_since(last.at);
            let base = &last.counters;
            current.rx = rate(c.rx, base.rx, t);
            current.tx = rate(c.tx, base.tx, t);
            current.disk_read = rate(c.read, base.read, t);
            current.disk_write = rate(c.write, base.write, t);
            if let (Some(cpu), Some(system), Some(n)) = (
                rate(c.cpu_ns, base.cpu_ns, t),
                rate(c.system_cpu_ns, base.system_cpu_ns, t),
                c.cores,
            ) && system > 0.0
                && n > 0
            {
                current.cpu = Some(cpu / system * f64::from(n) * 100.0)
            }
        }
        (
            current,
            Some(Sample {
                at,
                started: obs.started,
                counters: c,
            }),
        )
    }

    fn aggregate(snapshot: &Snapshot) -> Self {
        let rows = snapshot
            .apps
            .values()
            .chain(snapshot.services.values())
            .filter(|m| m.status == Status::Running)
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return Self::default();
        }
        // Do not display a partial value as the total when one busy container
        // is missing a counter or has only a single sample.
        let sum = |f: fn(&Metrics) -> Option<u64>| {
            rows.iter().try_fold(0_u64, |acc, m| acc.checked_add(f(m)?))
        };
        Self {
            status: Status::Running,
            cpu: rows.iter().map(|m| m.cpu).sum(),
            memory: sum(|m| m.memory),
            pids: sum(|m| m.pids),
            rx: rows.iter().map(|m| m.rx).sum(),
            tx: rows.iter().map(|m| m.tx).sum(),
            disk_read: rows.iter().map(|m| m.disk_read).sum(),
            disk_write: rows.iter().map(|m| m.disk_write).sum(),
            cpu_limit: rows.iter().map(|m| m.cpu_limit).sum(),
            memory_limit: sum(|m| m.memory_limit),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn observation(started: u64, cpu: u64, system: u64, rx: u64) -> Observation {
        Observation {
            phase: Phase::Running,
            started: Some(started),
            health: None,
            cpu_limit: Some(2.),
            memory_limit: None,
            counters: Some(Counters {
                cpu_ns: Some(cpu),
                system_cpu_ns: Some(system),
                cores: Some(4),
                rx: Some(rx),
                ..Counters::default()
            }),
        }
    }
    #[test]
    fn rates_require_two_samples_and_reset_after_restart() {
        let now = Instant::now();
        let later = now + Duration::from_secs(2);
        let (first, sample) = Metrics::measure(observation(1, 10, 20, 120), None, now, 100);
        assert!(first.cpu.is_none() && first.rx.is_none());
        let (second, _) =
            Metrics::measure(observation(1, 40, 120, 180), sample.as_ref(), later, 102);
        assert_eq!(
            (second.cpu, second.rx, second.uptime),
            (Some(120.), Some(30.), Some(101))
        );
        let (restarted, _) =
            Metrics::measure(observation(2, 50, 130, 220), sample.as_ref(), later, 102);
        assert_eq!((restarted.cpu, restarted.rx), (None, None));
        let (reset, _) = Metrics::measure(observation(1, 1, 20, 1), sample.as_ref(), later, 102);
        assert_eq!((reset.cpu, reset.rx), (None, None));
    }
    #[test]
    fn totals_require_complete_running_samples() {
        let mut snapshot = Snapshot::default();
        for (name, status, rx) in [
            ("a", Status::Running, Some(12.)),
            ("b", Status::Running, None),
            ("old", Status::Stopped, Some(42.)),
        ] {
            snapshot.apps.insert(
                name.into(),
                Metrics {
                    status,
                    rx,
                    memory: Some(1024),
                    ..Default::default()
                },
            );
        }
        let m = Metrics::aggregate(&snapshot);
        assert_eq!(m.memory, Some(2048));
        assert!(m.rx.is_none());
    }
}
