//! Review workspace changes. Application and verification are separate decisions.
mod actions;
mod lines;
mod render;

use crate::intelligence::{reports::Picker, worker::Task};
use actions::{Action, Review, Update};
use capsule_patches::Patch;
use crossterm::event::{KeyCode, KeyEvent};
use lines::File;
use tokio::runtime::Handle;

#[derive(Default)]
pub struct Patches {
    name: Option<String>,
    picker: Option<Picker>,
    offline: bool,
    task: Option<Task<Update>>,
    items: Vec<Patch>,
    index: usize,
    files: Vec<File>,
    file: usize,
    original: Option<File>,
    review: Option<Review>,
    details: bool,
    horizontal: usize,
    scroll: usize,
    limit: usize,
    unified: bool,
    note: String,
}

impl Patches {
    pub fn open(&mut self, name: Option<&str>, offline: bool) {
        if self.busy() && self.name.as_deref() == name {
            return;
        }
        *self = Self {
            name: name.map(str::to_owned),
            offline,
            ..Default::default()
        };
        self.reload();
    }
    fn reload(&mut self) {
        if let Some(name) = self.name.clone() {
            self.task = Some(Task::spawn("Reading patch history", move |_| {
                actions::load(&name, String::new())
            }));
        }
    }
    fn choose(&mut self, index: usize) {
        self.index = index.min(self.items.len().saturating_sub(1));
        self.file = 0;
        self.details = false;
        self.scroll = 0;
        self.horizontal = 0;
        self.original = None;
        self.review = None;
        self.files = self
            .items
            .get(self.index)
            .map(|p| File::parse(&p.diff))
            .unwrap_or_default();
    }
    pub fn busy(&self) -> bool {
        self.task.is_some()
    }
    pub fn editing(&self) -> bool {
        self.picker.is_some()
            || self.busy()
            || self.details
            || self.original.is_some()
            || self.review.is_some()
    }
    pub fn tick(&mut self) -> bool {
        if let Some(menu) = &mut self.picker {
            return menu.tick();
        }
        let Some(result) = self.task.as_ref().and_then(Task::poll) else {
            return false;
        };
        self.task = None;
        self.note.clear();
        match result {
            Err(e) => self.note = e,
            Ok(Update::List { items, notice }) => {
                let selected = self.items.get(self.index).map(|i| i.id.as_str());
                let index = items
                    .iter()
                    .position(|i| Some(i.id.as_str()) == selected)
                    .unwrap_or_default();
                self.items = items;
                self.choose(index);
                self.details = notice.starts_with("Exported ");
                self.note = notice;
            }
            Ok(Update::Original(file)) => {
                self.original = Some(file);
                self.scroll = 0;
                self.horizontal = 0;
            }
            Ok(Update::Confirm(review)) => {
                self.review = Some(review);
                self.scroll = 0;
            }
        }
        true
    }
    pub fn cancel(&mut self) {
        self.note.clear();
        self.picker = None;
        if let Some(t) = &self.task {
            t.cancel();
            self.note = "Cancellation requested.".into();
        }
        self.review = None;
        self.original = None;
        self.details = false;
        self.scroll = 0;
        self.horizontal = 0;
    }
    fn prepare(&mut self, action: Action) {
        let Some(name) = self.name.clone() else {
            return;
        };
        let Some(p) = self.items.get(self.index).cloned() else {
            return;
        };
        let offline = self.offline;
        self.task = Some(Task::spawn("Checking patch", move |_| {
            Review::prepare(action, &name, &p, offline)
        }));
    }
    fn execute(&mut self) {
        let Some(name) = self.name.clone() else {
            return;
        };
        let Some(p) = self.items.get(self.index).cloned() else {
            return;
        };
        let Some(review) = self.review.take() else {
            return;
        };
        let offline = self.offline;
        self.task = Some(Task::spawn(review.action.label(), move |cancel| {
            Handle::current().block_on(review.run(&name, &p, offline, cancel))
        }));
    }
    fn file(&self) -> Option<&File> {
        self.original.as_ref().or_else(|| self.files.get(self.file))
    }
    fn original(&mut self) {
        let Some(name) = self.name.clone() else {
            return;
        };
        let Some(p) = self.items.get(self.index).cloned() else {
            return;
        };
        let Some(file) = self.file().map(|f| f.name.clone()) else {
            return;
        };
        self.task = Some(Task::spawn("Checking original content", move |token| {
            Handle::current().block_on(async {
                tokio::select! {
                    _=token.cancelled()=>anyhow::bail!("Cancelled"),
                    done=actions::original(name,p,file)=>done,
                }
            })
        }));
    }

    pub fn key(&mut self, k: KeyEvent) {
        use KeyCode::*;
        if k.code == Esc {
            self.cancel();
            return;
        }
        if self.busy() {
            return;
        }
        if let Some(menu) = &mut self.picker {
            if let Some(name) = menu.select(k.code) {
                self.open(Some(&name), self.offline)
            }
            return;
        }
        if !self.details {
            self.note.clear();
        }
        match k.code {
            Up => self.scroll = self.scroll.saturating_sub(1),
            Down => self.scroll = (self.scroll + 1).min(self.limit),
            PageUp => self.scroll = self.scroll.saturating_sub(10),
            PageDown => self.scroll = (self.scroll + 10).min(self.limit),
            Home => self.scroll = 0,
            End => self.scroll = self.limit,
            Char('y' | 'Y') if self.review.is_some() => self.execute(),
            Char('n' | 'N') if self.review.is_some() => self.cancel(),
            _ if self.review.is_some() || self.details => {}
            Char('h') => self.horizontal = self.horizontal.saturating_sub(8),
            Char('l') => {
                self.horizontal =
                    (self.horizontal + 8).min(self.file().map_or(0, |f| f.widest.saturating_sub(1)))
            }
            _ if self.original.is_some() => {}
            Char('g') => self.reload(),
            Char('f') => self.picker = Some(Picker::open()),
            Char('[') => self.choose(self.index.saturating_sub(1)),
            Char(']') => self.choose(self.index + 1),
            Char(',' | '.') => {
                self.file = if k.code == Char(',') {
                    self.file.saturating_sub(1)
                } else {
                    (self.file + 1).min(self.files.len().saturating_sub(1))
                };
                self.scroll = 0;
                self.horizontal = 0;
            }
            Char('u') => {
                self.unified = !self.unified;
                self.scroll = 0;
                self.horizontal = 0;
            }
            Char('a') => self.prepare(Action::Apply),
            Char('x') => self.prepare(Action::Reject),
            Char('r') => self.prepare(Action::Revert),
            Char('e') => self.prepare(Action::Export),
            Char('E') => self.prepare(Action::Sequence),
            Char('v') => self.prepare(Action::Verify),
            Char('o') => self.original(),
            Char('i') | Enter if !self.items.is_empty() => {
                self.details = true;
                self.scroll = 0;
            }
            _ => {}
        }
    }
}
