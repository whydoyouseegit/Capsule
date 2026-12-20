//! Live logs. Only filtered, complete runtime records cross the UI boundary.
mod buffer;
mod output;
mod view;

use buffer::Buffer;
use capsule_core::store::Instance;
use capsule_runtime::{Deployment, Engine, observe::LogLine};
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers};
use std::time::{Duration, Instant};
use tokio::{
    sync::mpsc,
    task::{JoinHandle, JoinSet},
};

struct Feed {
    task: JoinHandle<()>,
    streams: Vec<mpsc::Receiver<LogLine>>,
    status: mpsc::Receiver<&'static str>,
    batch: std::collections::VecDeque<(usize, LogLine)>,
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Feed {
    fn start(d: Deployment, keys: Vec<String>) -> Self {
        let (senders, streams): (Vec<_>, Vec<_>) =
            (0..=d.services.len()).map(|_| mpsc::channel(64)).unzip();
        let (tx, status) = mpsc::channel(8);
        let task = tokio::spawn(async move {
            let Ok(Ok(engine)) =
                tokio::time::timeout(Duration::from_secs(3), Engine::connect()).await
            else {
                let _ = tx
                    .send("Docker unavailable. Start the engine and press u to reconnect.")
                    .await;
                return;
            };
            let mut workers = JoinSet::new();
            for (index, sink) in senders.into_iter().enumerate() {
                let (engine, app, keys) = (engine.clone(), d.clone(), keys.clone());
                workers.spawn(async move {
                    let service = index.checked_sub(1).and_then(|i| app.services.get(i));
                    engine.follow_logs(&app, &keys, service, sink).await
                });
            }
            let _ = tx.send("Following Docker logs").await;
            let mut failed = false;
            while let Some(result) = workers.join_next().await {
                if !matches!(result, Ok(Ok(()))) {
                    failed = true;
                    let _ = tx.try_send("A log stream is unavailable. Press u to reconnect.");
                }
            }
            let _ = tx
                .send(if failed {
                    "Streams closed with errors. Press u to reconnect."
                } else {
                    "Streams ended. Press u to reconnect."
                })
                .await;
        });
        Self {
            task,
            streams,
            status,
            batch: std::collections::VecDeque::with_capacity(128),
        }
    }
}

#[derive(Default)]
pub struct Logs {
    buffer: Buffer,
    name: String,
    names: Vec<String>,
    target: Option<(Deployment, Vec<String>)>,
    feed: Option<Feed>,
    status: String,
    notice: String,
    cursor: Option<u64>,
    anchor: Option<u64>,
    paused: bool,
    wrap: bool,
    timestamps: bool,
    compact: bool,
    page: usize,
    line_offset: usize,
    more: bool,
    search: Option<(String, bool)>,
    output: output::Output,
}

impl Logs {
    pub fn open(&mut self, instance: Option<&Instance>, service: Option<&str>) {
        self.close();
        let Some(app) = instance else {
            self.status = "Select an application to follow its logs".into();
            return;
        };
        self.name = app.name.clone();
        self.names.push("app".into());
        self.names.extend(
            app.deployment
                .services
                .iter()
                .map(|s| s.spec.kind.name().to_owned()),
        );
        self.buffer.filter.source =
            service.and_then(|name| self.names.iter().position(|v| v.eq_ignore_ascii_case(name)));
        self.timestamps = true;
        self.compact = true;
        let keys = app
            .environment
            .iter()
            .filter(|(_, v)| v.secret)
            .map(|(k, _)| k.clone())
            .collect();
        self.target = Some((app.deployment.clone(), keys));
        self.connect();
    }

    fn connect(&mut self) {
        if let Some((d, keys)) = &self.target {
            if tokio::runtime::Handle::try_current().is_err() {
                self.status = "Async runtime unavailable".into();
                return;
            }
            self.feed = Some(Feed::start(d.clone(), keys.clone()));
            self.status = "Connecting to Docker".into();
            self.paused = false;
            self.cursor = None;
            self.anchor = None;
            let filter = std::mem::take(&mut self.buffer.filter);
            self.buffer = Buffer::default();
            self.buffer.filter = filter;
        }
    }

    pub fn close(&mut self) {
        // Keep the clipboard owner alive across screen changes on X11.
        *self = Self {
            output: std::mem::take(&mut self.output),
            ..Self::default()
        };
    }

    pub fn tick(&mut self) -> bool {
        let mut dirty = false;
        if let Some(note) = self.output.poll() {
            self.notice = note;
            dirty = true
        }
        if let Some(feed) = &mut self.feed {
            while let Ok(status) = feed.status.try_recv() {
                self.status = status.into();
                dirty = true
            }
            if !self.paused {
                let start = Instant::now();
                let batch = &mut feed.batch;
                // Round robin prevents a busy service from starving the app.
                while batch.len() < 128 && start.elapsed() < Duration::from_millis(2) {
                    let before = batch.len();
                    for (source, rx) in feed.streams.iter_mut().enumerate() {
                        if let Ok(line) = rx.try_recv() {
                            batch.push_back((source, line))
                        }
                    }
                    if before == batch.len() {
                        break;
                    }
                }
                batch
                    .make_contiguous()
                    .sort_by(|a, b| a.1.timestamp.cmp(&b.1.timestamp));
                dirty |= !batch.is_empty();
                while start.elapsed() < Duration::from_millis(4)
                    && let Some((source, line)) = batch.pop_front()
                {
                    self.buffer.push(source, line)
                }
            }
        }
        self.buffer.advance() || dirty
    }

    pub fn editing(&self) -> bool {
        self.search.is_some()
    }

    fn reset_filter(&mut self) {
        self.anchor = None;
        self.cursor = None;
        self.buffer.refresh();
    }

    fn edit(&mut self, key: KeyEvent) {
        let Some((query, regex)) = &mut self.search else {
            return;
        };
        match key.code {
            K::Esc => self.search = None,
            K::Enter => match self.buffer.filter.set(query, *regex) {
                Ok(()) => {
                    self.search = None;
                    self.reset_filter();
                }
                Err(e) => self.notice = e.into(),
            },
            K::Backspace => {
                query.pop();
            }
            K::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => query.clear(),
            K::Char(c) if !c.is_control() && query.len() + c.len_utf8() <= 256 => query.push(c),
            _ => {}
        }
    }

    fn move_by(&mut self, distance: isize) {
        let b = &self.buffer;
        if let Some(index) = b.index(self.cursor) {
            self.cursor = b
                .visible
                .get(
                    index
                        .saturating_add_signed(distance)
                        .min(b.visible.len() - 1),
                )
                .copied();
        }
    }

    pub fn scroll(&mut self, down: bool) {
        self.line_offset = 0;
        self.move_by(if down { 3 } else { -3 })
    }

    fn jump_error(&mut self, previous: bool) {
        let top = if previous {
            self.buffer.index(self.cursor).unwrap_or_default()
        } else {
            self.buffer.visible.len()
        };
        if let Some(id) = self
            .buffer
            .visible
            .range(..top)
            .rev()
            .find(|id| self.buffer.row(**id).is_some_and(|e| e.level >= 5))
        {
            self.cursor = Some(*id);
        } else {
            self.notice = "No matching error".into()
        }
    }

    fn range(&self) -> Option<std::ops::RangeInclusive<usize>> {
        let cursor = self.buffer.index(self.cursor)?;
        let anchor = self.buffer.index(self.anchor.or(self.cursor))?;
        Some(cursor.min(anchor)..=cursor.max(anchor))
    }

    fn lines(&self, all: bool, limit: usize) -> String {
        let mut out = String::new();
        let Some(mut range) = self.range() else {
            return out;
        };
        if all {
            range = 0..=self.buffer.visible.len() - 1
        }
        for id in self.buffer.visible.range(range) {
            if let Some(row) = self.buffer.row(*id) {
                let line = row.format(&self.names);
                if out.len() + line.len() + 1 > limit {
                    break;
                }
                out.push_str(&line);
                out.push('\n');
            }
        }
        out
    }

    /// The AI flow also requests permission and applies its own redaction.
    pub fn selection(&self) -> String {
        self.lines(false, 32 * 1024)
    }

    pub fn key(&mut self, key: KeyEvent) {
        self.notice.clear();
        if self.editing() {
            return self.edit(key);
        }
        if self.wrap && matches!(key.code, K::Char('n' | 'p')) {
            self.move_by(0);
            if key.code == K::Char('p') {
                self.line_offset = self.line_offset.saturating_sub(self.page);
            } else if self.more {
                self.line_offset = (self.line_offset + self.page).min(8192);
            }
            return;
        }
        self.line_offset = 0;
        let filter = &mut self.buffer.filter;
        match key.code {
            K::Char('/' | 'r') => {
                self.search = Some((filter.query.clone(), key.code == K::Char('r')))
            }
            K::Char('x') => {
                *filter = Default::default();
                self.reset_filter()
            }
            K::Char('c') => {
                let next = filter.source.map_or(0, |i| i + 1);
                filter.source = (next < self.names.len()).then_some(next);
                self.reset_filter();
            }
            K::Char('l') => {
                filter.level = (filter.level + 1) % buffer::LEVELS.len();
                self.reset_filter()
            }
            K::Up => self.move_by(-1),
            K::Down => self.move_by(1),
            K::PageUp => self.move_by(-(self.page.max(1) as isize)),
            K::PageDown => self.move_by(self.page.max(1) as isize),
            K::Home => self.cursor = self.buffer.visible.front().copied(),
            K::End | K::Char('f') => {
                self.cursor = None;
                self.paused = false;
                self.anchor = None;
            }
            K::Char(' ') => self.paused = !self.paused,
            K::Char('e' | 'E') => self.jump_error(key.code == K::Char('E')),
            K::Char('t') => self.timestamps = !self.timestamps,
            K::Char('w') => self.wrap = !self.wrap,
            K::Char('j') => self.compact = !self.compact,
            K::Char('u') => self.connect(),
            K::Char('v') => {
                if self.anchor.take().is_none() {
                    self.move_by(0);
                    self.anchor = self.cursor;
                }
            }
            K::Char('y' | 'o') => {
                let export = key.code == K::Char('o');
                if export && self.buffer.filtering() {
                    self.notice = "Finish filtering before exporting".into();
                } else {
                    self.notice = self
                        .output
                        .submit(export, self.lines(export, usize::MAX))
                        .into();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pause_preserves_queue_and_floods_yield_between_batches() -> anyhow::Result<()> {
        let (tx, rx) = mpsc::channel(512);
        let (_, status) = mpsc::channel(1);
        let feed = Feed {
            task: tokio::spawn(std::future::pending()),
            streams: vec![rx],
            status,
            batch: Default::default(),
        };
        let mut viewer = Logs {
            feed: Some(feed),
            paused: true,
            ..Default::default()
        };
        for i in 0..512 {
            tx.try_send(LogLine {
                timestamp: None,
                stderr: false,
                text: format!("event {i}"),
            })?;
        }
        assert!(!viewer.tick());
        assert_eq!(viewer.buffer.len(), 0);
        viewer.paused = false;
        viewer.tick();
        assert!(viewer.buffer.len() <= 128);
        while viewer.tick() {}
        assert_eq!(viewer.buffer.len(), 512);
        assert!(viewer.selection().contains("event 511"));
        viewer.close();
        assert!(tx.is_closed());
        assert!(viewer.selection().is_empty());
        Ok(())
    }
}
