use super::*;
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use std::collections::VecDeque;

const WINDOWS: [(&str, u64); 4] = [("1m", 60), ("5m", 300), ("15m", 900), ("1h", 3600)];
const LABELS: [&str; 7] = ["CPU", "Memory", "RX", "TX", "Read", "Write", "PIDs"];
const POINT_BUDGET: usize = 180_000;

#[derive(Clone, Copy)]
struct Point {
    time: Instant,
    values: [Option<f64>; 7],
}
impl Point {
    fn new(time: Instant, m: &Metrics) -> Self {
        Self {
            time,
            values: [
                m.cpu,
                m.memory.map(|x| x as f64),
                m.rx,
                m.tx,
                m.disk_read,
                m.disk_write,
                m.pids.map(|x| x as f64),
            ],
        }
    }
}
#[derive(Default)]
struct Series {
    title: String,
    latest: Metrics,
    points: VecDeque<Point>,
}
impl Series {
    fn push(&mut self, metrics: &Metrics, at: Instant, cap: usize) {
        self.latest = metrics.clone();
        if self.points.back().is_some_and(|p| at <= p.time) {
            return;
        }
        while self.points.len() >= cap
            || self
                .points
                .front()
                .is_some_and(|p| at.saturating_duration_since(p.time) > Duration::from_secs(3600))
        {
            self.points.pop_front();
        }
        if metrics.status == Status::Running {
            self.points.push_back(Point::new(at, metrics));
        }
    }

    fn stats(&self, column: usize, at: Instant, seconds: u64, columns: usize) -> Stats {
        let mut stats = Stats {
            buckets: vec![None; columns],
            ..Stats::default()
        };
        for point in self.points.iter().rev() {
            let age = at.saturating_duration_since(point.time).as_secs_f64();
            if age >= seconds as f64 {
                break;
            }
            if let Some(value) = point.values[column] {
                stats.add(value, age / seconds as f64);
            }
        }
        stats
    }
}

#[derive(Default)]
struct Stats {
    buckets: Vec<Option<f64>>,
    min: Option<f64>,
    max: Option<f64>,
    sum: f64,
    count: u32,
}
impl Stats {
    fn add(&mut self, value: f64, relative_age: f64) {
        self.min = Some(self.min.map_or(value, |x| x.min(value)));
        self.max = Some(self.max.map_or(value, |x| x.max(value)));
        self.sum += value;
        self.count += 1;
        let width = self.buckets.len();
        if width > 0 {
            // Keep short spikes visible at longer time ranges. Never fill gaps.
            let idx = width.saturating_sub(1 + (relative_age * width as f64) as usize);
            let slot = &mut self.buckets[idx];
            *slot = Some(slot.map_or(value, |v| value.max(v)));
        }
    }
    fn avg(&self) -> Option<f64> {
        (self.count > 0).then(|| self.sum / f64::from(self.count))
    }
    fn graph(&self, ascii: bool, height: u16, row: u16) -> String {
        let glyphs = if ascii {
            ['.', '-', '=', ':', '+', '*', '#', '@']
        } else {
            ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█']
        };
        let peak = self.max.unwrap_or_default();
        self.buckets
            .iter()
            .map(|point| match point {
                None => ' ',
                Some(v) => {
                    let fraction = if peak > 0. { v / peak } else { 0. };
                    let value = (fraction * f64::from(height * 8)).round().max(1.) as u16;
                    let bottom = (height - 1 - row) * 8;
                    match value.saturating_sub(bottom).min(8) {
                        0 => ' ',
                        n => glyphs[usize::from(n - 1)],
                    }
                }
            })
            .collect()
    }
}

fn bytes(mut v: f64) -> String {
    let mut unit = "B";
    for next in ["KiB", "MiB", "GiB", "TiB", "PiB"] {
        if v < 1024. {
            break;
        }
        unit = next;
        v /= 1024.;
    }
    if v >= 100.0 || unit == "B" {
        format!("{v:.0} {unit}")
    } else {
        format!("{v:.1} {unit}")
    }
}
fn fmt(n: Option<f64>, idx: usize) -> String {
    match n {
        Some(v) => match idx {
            0 => format!("{v:.1}%"),
            1 => bytes(v),
            6 => format!("{v:.0}"),
            _ => format!("{}/s", bytes(v)),
        },
        None => "--".into(),
    }
}

#[derive(Default)]
pub struct Resources {
    targets: Vec<String>,
    series: BTreeMap<String, Series>,
    current: String,
    selected: Option<String>,
    window: usize,
    at: Option<Instant>,
    host: Host,
    online: bool,
}

impl Resources {
    pub fn select(&mut self, instance: Option<&Instance>, service: Option<&str>) {
        self.current = instance.map_or_else(String::new, |i| {
            service.map_or_else(
                || i.deployment.id.clone(),
                |s| format!("{}/{s}", i.deployment.id),
            )
        });
    }
    pub fn update(&mut self, data: &Snapshot, selected: Option<&Instance>) {
        let Some(at) = data.sampled else { return };
        let name = selected.map(|i| i.deployment.id.clone());
        if self.selected != name {
            self.selected = name;
            self.select(selected, None);
        }
        if self.at == Some(at) {
            return;
        }
        self.at = Some(at);
        self.host = data.host;
        self.online = data.engine.is_some();
        let count = 1 + data
            .instances
            .iter()
            .map(|i| 1 + i.deployment.services.len())
            .sum::<usize>();
        let cap = (POINT_BUDGET / count).clamp(1, 7201);
        let mut active = BTreeMap::new();
        self.targets.clear();
        let mut add = |id: String, title: String, m: &Metrics| {
            let mut item = self.series.remove(&id).unwrap_or_default();
            item.title = title;
            item.push(m, at, cap);
            self.targets.push(id.clone());
            active.insert(id, item);
        };
        add(
            String::new(),
            "All running apps + services".into(),
            &data.total,
        );
        let no_data = Metrics::default();
        for app in &data.instances {
            add(
                app.deployment.id.clone(),
                app.name.clone(),
                data.app(&app.name).unwrap_or(&no_data),
            );
            for s in &app.deployment.services {
                let kind = s.spec.kind.name();
                add(
                    format!("{}/{kind}", app.deployment.id),
                    format!("{} / {kind}", app.name),
                    data.service(&app.name, kind).unwrap_or(&no_data),
                );
            }
        }
        self.series = active;
        if !self.series.contains_key(&self.current) {
            self.current.clear()
        }
    }

    pub fn editing(&self) -> bool {
        false
    }
    pub fn scroll(&mut self, down: bool) {
        if self.targets.is_empty() {
            return;
        }
        let n = self.targets.len();
        let pos = self
            .targets
            .iter()
            .position(|k| k == &self.current)
            .unwrap_or(0);
        self.current
            .clone_from(&self.targets[(pos + if down { 1 } else { n - 1 }) % n]);
    }
    pub fn key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.scroll(false),
            KeyCode::Down | KeyCode::Char('j') => self.scroll(true),
            KeyCode::Home | KeyCode::Char('a') => self.current.clear(),
            KeyCode::Char('+' | '=' | 't' | ']') => self.window = (self.window + 1) % WINDOWS.len(),
            KeyCode::Char('-' | '[') => {
                self.window = (self.window + WINDOWS.len() - 1) % WINDOWS.len()
            }
            _ => (),
        }
    }
    pub fn render(&mut self, f: &mut Frame<'_>, area: Rect, t: &Theme) {
        if area.is_empty() {
            return;
        }
        let (Some(series), Some(at)) = (self.series.get(&self.current), self.at) else {
            f.render_widget(
                Paragraph::new("Collecting system metrics...").style(Style::new().fg(t.muted)),
                area,
            );
            return;
        };
        let w = usize::from(area.width);
        let h = area.height;
        let mut row = |i: u16, line: Line<'_>| {
            if i < h {
                f.render_widget(
                    Paragraph::new(line),
                    Rect::new(area.x, area.y + i, area.width, 1),
                )
            }
        };
        let strong = |color: Color| Style::new().fg(color).add_modifier(Modifier::BOLD);
        let text = Style::new().fg(t.text);
        let muted = Style::new().fg(t.secondary);
        let (window, seconds) = WINDOWS[self.window];
        let selection = if w >= 66 {
            WINDOWS
                .iter()
                .map(|(name, _)| {
                    if *name == window {
                        format!("[{name}]")
                    } else {
                        (*name).to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join("  ")
        } else {
            window.into()
        };
        row(
            0,
            Line::from(vec![
                Span::styled(format!("{selection}   "), strong(t.accent)),
                Span::styled(&series.title, strong(t.text)),
            ]),
        );
        let m = &series.latest;
        let mut line = format!(
            "Host   CPU {}   RAM {} / {}",
            fmt(self.host.cpu, 0),
            fmt(self.host.memory.map(|v| v as f64), 1),
            fmt(self.host.memory_total.map(|v| v as f64), 1)
        );
        if let Some(disk) = self.host.disk_available {
            line.push_str(&format!("   Free {}", bytes(disk as f64)))
        }
        row(1, Line::styled(line, muted));
        let status = if !self.online {
            "Docker unavailable".to_string()
        } else if self.current.is_empty() && m.status != Status::Running {
            "No running containers".into()
        } else if m.status != Status::Running {
            format!("{:?}   Sampling inactive", m.status)
        } else if series.points.len() < 2 {
            "Accumulating samples...".into()
        } else {
            format!(
                "{} samples",
                series
                    .points
                    .iter()
                    .filter(|p| at.saturating_duration_since(p.time).as_secs() < seconds)
                    .count()
            )
        };
        let mut limits = String::new();
        if let Some(cpu) = m.cpu_limit {
            limits.push_str(&format!("    Limit  {cpu:.1} CPU"))
        }
        if let Some(ram) = m.memory_limit {
            limits.push_str(&format!(" / {}", bytes(ram as f64)))
        }
        if let Some(storage) = m.storage {
            limits.push_str(&format!("    Storage {}", bytes(storage as f64)))
        }
        row(
            2,
            Line::from(vec![
                Span::styled(
                    status,
                    Style::new().fg(if self.online { t.info } else { t.warning }),
                ),
                Span::styled(limits, muted),
            ]),
        );
        let dense = h < 20;
        let wide = w >= 70;
        let head = if dense { 3 } else { 4 };
        let step = (h.saturating_sub(head + 2) / 7).clamp(1, 5);
        let height = if wide { step } else { 1 };
        let chart = if wide {
            w.saturating_sub(60)
        } else {
            w.saturating_sub(22)
        }
        .min(600);
        let header = if wide {
            format!(
                "{:<8}{:>12}{:>12}{:>12}{:>12}",
                "Metric", "Now", "Min", "Avg", "Max"
            )
        } else {
            format!("{:<8}{:>12}", "Metric", "Now")
        };
        row(head, Line::styled(header, Style::new().fg(t.muted)));
        let current = Point::new(at, m);
        let palette = [
            t.accent,
            t.info,
            t.success,
            t.warning,
            t.info,
            t.accent,
            t.secondary,
        ];
        for (i, label) in LABELS.iter().enumerate() {
            let y = head + 1 + (i as u16) * step;
            if y >= h.saturating_sub(1) {
                break;
            }
            let stats = series.stats(i, at, seconds, chart);
            let limit = match i {
                0 => m.cpu_limit.map(|n| n * 100.),
                1 => m.memory_limit.map(|n| n as f64),
                _ => None,
            };
            let color = match current.values[i].zip(limit) {
                Some((v, max)) if v >= 0.98 * max => t.error,
                Some((v, max)) if v >= 0.85 * max => t.warning,
                _ => palette[i],
            };
            let mut cells = vec![
                Span::styled(format!("{label:<8}"), strong(color)),
                Span::styled(format!("{:>12}", fmt(current.values[i], i)), text),
            ];
            if wide {
                for val in [stats.min, stats.avg(), stats.max] {
                    cells.push(Span::styled(format!("{:>12}", fmt(val, i)), muted));
                }
            }
            for offset in 0..height {
                let mut line = if offset == height / 2 {
                    std::mem::take(&mut cells)
                } else {
                    vec![Span::raw(" ".repeat(56))]
                };
                if chart > 0 {
                    line.push(Span::styled(
                        format!("  {}", stats.graph(t.ascii, height, offset)),
                        Style::new().fg(color),
                    ))
                }
                row(y + offset, Line::from(line));
            }
            if !wide && !dense {
                row(
                    y + 1,
                    Line::styled(
                        format!(
                            "Min {}  Avg {}  Max {}",
                            fmt(stats.min, i),
                            fmt(stats.avg(), i),
                            fmt(stats.max, i)
                        ),
                        muted,
                    ),
                );
            }
        }
        if h >= 6 {
            row(
                h - 1,
                Line::styled("Up/Down Target    a All    +/- Time range", muted),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_expires_and_does_not_invent_zeroes() {
        let mut s = Series::default();
        let start = Instant::now();
        let one = Metrics {
            status: Status::Running,
            cpu: Some(10.),
            ..Default::default()
        };
        let two = Metrics {
            cpu: Some(30.),
            ..one.clone()
        };
        s.push(&one, start, 3);
        s.push(&one, start, 3);
        let later = start + Duration::from_secs(61);
        s.push(&two, later, 3);
        let last = s.stats(0, later, 60, 8);
        let both = s.stats(0, later, 300, 8);
        assert_eq!(last.avg(), Some(30.));
        assert_eq!(
            (both.min, both.max, both.avg()),
            (Some(10.), Some(30.), Some(20.))
        );
        assert_eq!(s.stats(1, later, 60, 8).graph(true, 1, 0), "        ");
        s.push(&one, later + Duration::from_secs(3601), 3);
        assert_eq!(s.points.len(), 1);
    }

    #[test]
    fn dashboards_render_even_without_docker() -> anyhow::Result<()> {
        use ratatui::{Terminal, backend::TestBackend};
        let theme = crate::theme::load("monochrome", "none", true, true)?;
        let mut resources = Resources::default();
        resources.update(
            &Snapshot {
                sampled: Some(Instant::now()),
                ..Snapshot::default()
            },
            None,
        );
        for (w, h) in [(0, 0), (1, 1), (24, 6), (90, 24), (145, 60)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h))?;
            terminal.draw(|f| resources.render(f, f.area(), &theme))?;
            if w >= 90 {
                let screen = terminal
                    .backend()
                    .buffer()
                    .content()
                    .iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>();
                assert!(screen.contains("Docker unavailable"));
                assert!(screen.contains("PIDs"));
            }
        }
        Ok(())
    }
}
