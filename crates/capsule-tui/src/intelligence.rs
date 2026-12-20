//! Project advice, with a mandatory per-request review of the exact evidence.
mod backend;
mod editor;
mod home_chat;
mod render;
pub(crate) mod reports;
pub(crate) mod worker;

use backend::{Event, Preview, Query, Turn};
use capsule_ai::{Config, Kind, Ledger, Session, providers};
use crossterm::event::{KeyCode, KeyEvent};
use editor::Editor;
use serde_json::json;
use std::sync::{Arc, mpsc};
use tokio::runtime::Handle;
use worker::{Task, home};

const ACTIONS: [(&str, &str); 7] = [
    (
        "Explain application",
        "Explain this application's purpose, architecture and entry points.",
    ),
    (
        "Analyze recent errors",
        "Analyze recent runtime errors. Separate observations from hypotheses.",
    ),
    (
        "Diagnose startup failure",
        "Explain why startup may be failing and which safe checks to perform.",
    ),
    (
        "Explain services",
        "Describe managed services and how they relate to this application.",
    ),
    (
        "Suggest improvements",
        "Suggest low-risk improvements grounded in the supplied files.",
    ),
    (
        "Generate capsule configuration",
        "Propose only reversible capsule.yaml settings for this project. Leave sources and dependencies unchanged.",
    ),
    (
        "Review latest patch",
        "Review the supplied patch, its compatibility risks and verification status.",
    ),
];

#[derive(Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Browse,
    Compose,
    Actions,
    Providers,
    Model,
    Models,
    Clear,
}

pub struct Chat {
    home: home_chat::HomeChat,
    pub history_enabled: bool,
    name: Option<String>,
    picker: Option<reports::Picker>,
    offline: bool,
    config: Config,
    saved: Config,
    mode: Mode,
    prompt: Editor,
    model: Editor,
    models: Vec<String>,
    menu: usize,
    questions: Vec<String>,
    turns: Vec<Turn>,
    scroll: usize,
    limit: usize,
    note: String,
    logs: Option<String>,
    preview: Option<Box<Preview>>,
    task: Option<Task<Event>>,
    session: Arc<tokio::sync::Mutex<Session>>,
    stream: Option<mpsc::Receiver<String>>,
    draft: String,
}

impl Default for Chat {
    fn default() -> Self {
        Self {
            home: home_chat::HomeChat::default(),
            history_enabled: true,
            name: None,
            picker: None,
            offline: false,
            config: Config::default(),
            saved: Config::default(),
            mode: Mode::Browse,
            prompt: Editor::default(),
            model: Editor::default(),
            models: vec![],
            menu: 0,
            questions: vec![],
            turns: vec![],
            scroll: 0,
            limit: 0,
            note: String::new(),
            logs: None,
            preview: None,
            task: None,
            session: Arc::default(),
            stream: None,
            draft: String::new(),
        }
    }
}

impl Chat {
    pub fn open(&mut self, name: Option<&str>, offline: bool) {
        if self.busy() && self.name.as_deref() == name && self.offline == offline {
            return;
        }
        let history = self.history_enabled;
        *self = Self {
            home: std::mem::take(&mut self.home),
            history_enabled: history,
            offline,
            name: name.map(String::from),
            ..Self::default()
        };
        let name = self.name.clone();
        self.task = Some(Task::spawn("Opening conversation", move |_| {
            backend::load(name.as_deref(), history)
        }));
    }

    pub fn analyze_logs(&mut self, logs: String) {
        if self.busy()
            && self
                .task
                .as_ref()
                .is_some_and(|t| t.label != "Opening conversation")
        {
            self.note = "Finish or cancel the current request before attaching logs.".into();
            return;
        }
        self.preview = None;
        self.logs = Some(logs);
        self.prompt
            .set("Explain the selected log entries and suggest safe next steps.");
        self.mode = Mode::Compose;
    }

    pub fn paste(&mut self, text: &str) {
        if self.mode == Mode::Compose && self.preview.is_none() && !self.busy() {
            self.prompt.insert(text);
        }
        if self.mode == Mode::Model && !self.busy() {
            self.model.insert(text);
        }
    }
    pub fn editing(&self) -> bool {
        self.picker.is_some() || self.mode != Mode::Browse || self.preview.is_some() || self.busy()
    }
    pub fn busy(&self) -> bool {
        self.task.is_some() || self.home.busy()
    }

    pub fn cancel(&mut self) {
        if self.home.cancel() {
            return;
        }
        self.picker = None;
        if let Some(t) = self.task.take() {
            t.cancel();
        }
        self.preview = None;
        self.mode = Mode::Browse;
        self.stream = None;
        self.draft.clear();
        self.note = "Cancelled".into();
    }

    pub fn tick(&mut self) -> bool {
        let mut dirty = self.home.tick();
        dirty |= self.picker.as_mut().is_some_and(reports::Picker::tick);
        if let Some(rx) = &self.stream
            && let Ok(text) = rx.try_recv()
        {
            self.draft = text;
            dirty = true;
        }
        let Some(result) = self.task.as_ref().and_then(Task::poll) else {
            return dirty;
        };
        self.task = None;
        self.stream = None;
        self.draft.clear();
        self.note.clear();
        match result {
            Err(e) => self.note = e,
            Ok(Event::Loaded(c, h)) => {
                self.saved = c.clone();
                self.config = c;
                for record in h {
                    let mut question = record["question"].as_str().unwrap_or_default().to_owned();
                    if self.name.is_none() {
                        question = format!(
                            "[{}] {question}",
                            record["instance"].as_str().unwrap_or("-")
                        );
                    }
                    self.questions.push(question.clone());
                    self.turns.push(Turn {
                        question,
                        answer: record["answer"].as_str().unwrap_or_default().to_owned(),
                        details: String::new(),
                        usage: String::new(),
                        patch: None,
                    });
                }
            }
            Ok(Event::Models(v)) => {
                self.models = v;
                self.menu = 0;
                self.mode = Mode::Models;
            }
            Ok(Event::Preview(p)) => {
                self.preview = Some(p);
                self.scroll = 0;
            }
            Ok(Event::Answer(t)) => {
                self.questions.push(t.question.clone());
                self.turns.push(t);
                if self.turns.len() > 100 {
                    self.turns.remove(0);
                    self.questions.remove(0);
                }
                self.scroll = 0;
                self.logs = None;
                self.prompt = Editor::default();
            }
            Ok(Event::Cleared) => {
                self.turns.clear();
                self.questions.clear();
                self.scroll = 0;
                self.prompt = Editor::default();
                self.logs = None;
                self.note = "Conversation cleared.".into();
            }
        }
        true
    }
    fn prepare(&mut self, action: Option<usize>) {
        let Some(name) = self.name.clone() else {
            return;
        };
        if let Some(a) = action {
            self.prompt.set(ACTIONS[a].1);
        }
        let question = self.prompt.text.trim().to_owned();
        if question.is_empty() {
            return;
        }
        let recent = self
            .turns
            .iter()
            .rev()
            .take(4)
            .map(|t| json!({"question":t.question,"answer":t.answer}))
            .collect();
        let request = Query {
            config: self.config.clone(),
            name,
            offline: self.offline,
            question,
            action,
            recent,
            selected_logs: self.logs.clone(),
            peers: Vec::new(),
            fix: false,
            activity: Default::default(),
        };
        self.mode = Mode::Browse;
        self.task = Some(Task::spawn("Preparing context", move |token| {
            Handle::current().block_on(async {
                tokio::select! {
                    _=token.cancelled()=>anyhow::bail!("Cancelled"),
                    done=request.prepare()=>done,
                }
            })
        }));
    }
    fn submit(&mut self) {
        let Some(p) = self.preview.take() else { return };
        let (tx, rx) = mpsc::sync_channel(1);
        self.stream = Some(rx);
        let history = self.history_enabled;
        let session = self.session.clone();
        let label = if p.edit {
            "Generating proposal"
        } else {
            "Analyzing"
        };
        self.task = Some(Task::spawn(label, move |token| {
            Handle::current().block_on(p.submit(session, tx, history, token))
        }));
    }
    fn providers(&self) -> Vec<Kind> {
        capsule_ai::ALL
            .into_iter()
            .filter(|k| {
                if *k == Kind::Compatible && self.saved.provider != *k {
                    return false;
                }
                !(self.saved.local_only || self.offline)
                    || matches!(k, Kind::Ollama | Kind::Lmstudio)
            })
            .collect()
    }
    fn select(&mut self, kind: Kind) {
        let current = &self.saved;
        self.config = if current.provider == kind {
            current.clone()
        } else {
            Config {
                provider: kind,
                endpoint: None,
                use_key: false,
                model: String::new(),
                input_rate: None,
                output_rate: None,
                ..current.clone()
            }
        };
        self.config.enabled = true;
        self.note = "Session provider selected. Every request still requires review.".into();
        if !kind.cli() && self.config.model.is_empty() {
            self.start_model();
        }
    }
    fn start_model(&mut self) {
        self.model.set(&self.config.model);
        self.mode = Mode::Model;
    }

    fn choose(&mut self, key: KeyEvent) {
        let count = match self.mode {
            Mode::Models => self.models.len(),
            Mode::Providers => self.providers().len(),
            _ => ACTIONS.len(),
        };
        match key.code {
            KeyCode::Up => self.menu = self.menu.saturating_sub(1),
            KeyCode::Down => self.menu = (self.menu + 1).min(count.saturating_sub(1)),
            KeyCode::Enter if self.menu < count => match std::mem::take(&mut self.mode) {
                Mode::Providers => self.select(self.providers()[self.menu]),
                Mode::Models => self.config.model.clone_from(&self.models[self.menu]),
                Mode::Actions => self.prepare(Some(self.menu)),
                _ => {}
            },
            _ => {}
        }
    }
    fn scroll(&mut self, key: KeyCode) {
        let reverse = self.preview.is_none();
        let amount = if matches!(key, KeyCode::PageUp | KeyCode::PageDown) {
            10
        } else {
            1
        };
        match key {
            KeyCode::Home => self.scroll = if reverse { self.limit } else { 0 },
            KeyCode::End => self.scroll = if reverse { 0 } else { self.limit },
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                if matches!(key, KeyCode::Up | KeyCode::PageUp) == reverse {
                    self.scroll = self.scroll.saturating_add(amount).min(self.limit)
                } else {
                    self.scroll = self.scroll.saturating_sub(amount)
                }
            }
            _ => {}
        }
    }
    pub fn key(&mut self, k: KeyEvent) {
        use KeyCode::*;
        if k.code == Esc {
            self.picker = None;
            if self.busy() {
                self.cancel();
                return;
            }
            self.mode = Mode::Browse;
            self.preview = None;
            self.scroll = 0;
            self.note.clear();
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
        if self.mode == Mode::Browse && self.preview.is_none() {
            if k.code == Char('f') {
                self.picker = Some(reports::Picker::open());
                return;
            }
            if self.name.is_none() && !matches!(k.code, Char('p' | 'm' | 'h' | 'l')) {
                self.scroll(k.code);
                return;
            }
        }
        if self.preview.is_some() {
            match k.code {
                Char('y' | 'Y') => self.submit(),
                Char('n' | 'N') => self.cancel(),
                _ => self.scroll(k.code),
            }
            return;
        }
        match self.mode {
            Mode::Actions | Mode::Providers | Mode::Models => self.choose(k),
            Mode::Clear => {
                self.mode = Mode::Browse;
                if let Char('y' | 'Y') = k.code
                    && let Some(name) = self.name.clone()
                {
                    let history = self.history_enabled;
                    self.task = Some(Task::spawn("Clearing conversation", move |_| {
                        if history {
                            Ledger::open(&home()?)?.clear(Some(&name))?;
                        }
                        Ok(Event::Cleared)
                    }));
                }
            }
            Mode::Model => {
                if k.code == Enter {
                    let mut cfg = self.config.clone();
                    cfg.model = self.model.text.trim().to_owned();
                    if let Err(e) = cfg.validate() {
                        self.note = e.to_string();
                        return;
                    }
                    self.config = cfg;
                    self.mode = Mode::Browse;
                    self.note.clear();
                } else {
                    self.model.edit(k, &[]);
                }
            }
            Mode::Compose => {
                if k.code == Enter && k.modifiers.is_empty() {
                    self.prepare(None)
                } else if matches!(k.code, PageUp | PageDown) {
                    self.scroll(k.code)
                } else {
                    self.prompt.edit(k, &self.questions);
                }
            }
            Mode::Browse => {
                self.note.clear();
                self.menu = 0;
                match k.code {
                    Enter | Char('i') => self.mode = Mode::Compose,
                    Char('a') => self.mode = Mode::Actions,
                    Char('p') => self.mode = Mode::Providers,
                    Char('m') => self.start_model(),
                    Char('l') => {
                        let c = self.config.clone();
                        if (!providers::local(&c) && self.offline) || c.provider.cli() {
                            self.note =
                                "Use M for CLI model IDs or select a local provider.".into();
                        } else {
                            self.task = Some(Task::spawn("Discovering models", move |token| {
                                Handle::current().block_on(async{
                                tokio::select!{_=token.cancelled()=>anyhow::bail!("Cancelled"),done=backend::models(c)=>done}
                            })
                            }));
                        }
                    }
                    Char('x') => {
                        if self.logs.take().is_some() {
                            self.note = "Log attachment removed.".into()
                        } else {
                            self.mode = Mode::Clear;
                        }
                    }
                    Char('h') => self.scroll = self.limit,
                    _ => self.scroll(k.code),
                }
            }
        }
    }
}
