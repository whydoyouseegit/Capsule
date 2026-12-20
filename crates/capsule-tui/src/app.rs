use crate::{
    Options,
    actions::Job,
    diff::Patches,
    forms::{Dialog, Input, index},
    intelligence::Chat,
    logs::Logs,
    monitor::{Resources, Snapshot},
    theme::{self, Settings, Theme},
    wizard::Wizard,
};
use anyhow::{Context, Result, ensure};
use capsule_ai::{Config, Ledger};
use capsule_core::store::{Instance, Status};
use capsule_detect::env::Values;
use ratatui::layout::Rect;
use std::{collections::VecDeque, sync::Arc, time::Instant};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Dashboard,
    Applications,
    Services,
    Resources,
    Logs,
    Environment,
    Intelligence,
    Patches,
    Settings,
    Home,
}
pub const SCREENS: [Screen; 10] = [
    Screen::Dashboard,
    Screen::Applications,
    Screen::Services,
    Screen::Resources,
    Screen::Logs,
    Screen::Environment,
    Screen::Intelligence,
    Screen::Patches,
    Screen::Settings,
    Screen::Home,
];
impl Screen {
    pub fn title(self) -> &'static str {
        [
            "Dashboard",
            "Applications",
            "Services",
            "Resources",
            "Logs",
            "Environment",
            "Intelligence",
            "Patches",
            "Settings",
            "Home",
        ][self as usize]
    }
    pub fn parse(name: &str) -> Result<Self> {
        SCREENS.into_iter().find(|s|s.title().eq_ignore_ascii_case(name)).context("Unknown screen. Choose home, dashboard, applications, services, resources, logs, environment, intelligence, patches or settings")
    }
}
pub struct Notice {
    pub text: String,
    pub error: bool,
    pub at: Instant,
}
pub type Deltas = std::collections::BTreeMap<String, Option<String>>;
#[derive(Default)]
pub struct Hits {
    pub nav: Vec<(Rect, Screen)>,
    pub rows: Vec<(Rect, usize)>,
    pub body: Rect,
    pub footer: Vec<(Rect, char)>,
    pub palette: Vec<(Rect, usize)>,
}
pub struct App {
    pub home: crate::home::Session,
    pub data: Arc<Snapshot>,
    pub theme: Theme,
    pub prefs: Settings,
    pub options: Options,
    pub screen: Screen,
    pub sidebar: bool,
    pub nav: usize,
    pub name: Option<String>,
    pub service: Option<String>,
    pub row: usize,
    pub filter: String,
    pub running_only: bool,
    pub sort: usize,
    pub modal: Option<Dialog>,
    pub recent: Vec<usize>,
    pub ops: VecDeque<Notice>,
    pub pending: Option<Job>,
    pub busy: Option<(String, Instant, CancellationToken)>,
    pub stages: Vec<String>,
    pub activity: Option<String>,
    pub cycle: u64,
    pub palette_opened: Option<Instant>,
    pub exit: bool,
    pub hits: Hits,
    pub resources: Resources,
    pub logs: Logs,
    pub chat: Chat,
    pub patches: Patches,
    pub wizard: Option<Wizard>,
    pub ai: Config,
    pub usage: String,
    pub catalog: Vec<(String, String)>,
    pub cache_bytes: Option<u64>,
    pub cache_limit: u64,
    pub edits: Deltas,
    pub generated: Vec<String>,
    pub changes_for: Option<String>,
    pub cpu: VecDeque<u64>,
    pub ram: VecDeque<u64>,
    pub themes: Vec<String>,
    pub checked: bool,
    pub reveal: Option<(String, Instant)>,
    pub app_scroll: usize,
}
impl App {
    pub fn new(options: Options) -> Result<Self> {
        let settings = Settings::read();
        let error = settings.as_ref().err().map(ToString::to_string);
        let prefs = settings.unwrap_or_default();
        let home = crate::intelligence::worker::home()?;
        let ai = Config::read(&home).unwrap_or_default();
        let usage = if home.is_dir() {
            Ledger::open(&home)
                .and_then(|db| db.usage())
                .ok()
                .map(|rows| {
                    format!(
                        "{} requests",
                        rows.iter()
                            .filter_map(|r| r["requests"].as_u64())
                            .sum::<u64>()
                    )
                })
        } else {
            None
        }
        .unwrap_or_else(|| "No requests".into());
        Self::configured(options, prefs, ai, usage, error)
    }
    pub(crate) fn configured(
        options: Options,
        mut prefs: Settings,
        ai: Config,
        usage: String,
        error: Option<String>,
    ) -> Result<Self> {
        let screen = if let Some(s) = &options.screen {
            Screen::parse(s)?
        } else if options.instance.is_some() {
            Screen::Applications
        } else {
            Screen::parse(&prefs.screen).unwrap_or(Screen::Home)
        };
        if let Some(name) = &options.instance {
            capsule_security::name(name)?;
        }
        let original = prefs.theme.clone();
        if let Some(s) = options.theme.as_ref() {
            prefs.theme = s.clone()
        }
        let ascii = prefs.ascii
            || std::env::var_os("CAPSULE_ASCII").is_some()
            || std::env::var("TERM").as_deref() == Ok("dumb");
        let theme = theme::load(&prefs.theme, &prefs.colors, ascii, options.no_color);
        let warn = theme.as_ref().err().map(ToString::to_string).or(error);
        let mut theme = match theme {
            Ok(t) => t,
            Err(_) if options.theme.is_none() => {
                prefs.theme = "capsule-native".into();
                theme::load(&prefs.theme, &prefs.colors, ascii, options.no_color)?
            }
            Err(e) => return Err(e),
        };
        theme.icons = prefs.icon_mode().resolved(ascii);
        let themes = theme::list();
        let modal = options.preview.then(|| {
            Dialog::Themes(
                themes
                    .iter()
                    .position(|t| t == &prefs.theme)
                    .unwrap_or_default(),
                original,
            )
        });
        let mut app = Self {
            home: crate::home::Session::new(),
            data: Arc::default(),
            theme,
            prefs,
            screen,
            sidebar: false,
            nav: screen as usize,
            name: options.instance.clone(),
            service: None,
            row: 0,
            filter: String::new(),
            running_only: false,
            sort: 0,
            modal,
            recent: Vec::new(),
            ops: VecDeque::new(),
            pending: None,
            busy: None,
            stages: Vec::new(),
            activity: None,
            cycle: 0,
            palette_opened: None,
            exit: false,
            hits: Hits::default(),
            resources: Resources::default(),
            logs: Logs::default(),
            chat: Chat::default(),
            patches: Patches::default(),
            wizard: None,
            ai,
            usage,
            catalog: vec![],
            cache_bytes: None,
            cache_limit: capsule_core::cache::limit_mib(),
            edits: Deltas::new(),
            generated: vec![],
            changes_for: None,
            cpu: VecDeque::new(),
            ram: VecDeque::new(),
            themes,
            checked: false,
            reveal: None,
            app_scroll: 0,
            options,
        };
        app.chat.home_configure(&app.ai, app.options.offline);
        app.chat.history_enabled = app.prefs.history;
        if let Some(e) = warn {
            app.notify(e, true)
        }
        Ok(app)
    }
    pub fn note(&mut self, s: impl Into<String>) {
        self.notify(s.into(), false)
    }
    pub fn notify(&mut self, text: String, error: bool) {
        let text = crate::forms::clean(&text);
        if self
            .ops
            .front()
            .is_some_and(|n| n.text == text && n.error == error && n.at.elapsed().as_secs() < 8)
        {
            return;
        }
        if self.screen == Screen::Home && self.wizard.is_none() && !text.is_empty() {
            self.home.message(text.clone(), error);
        }
        self.ops.push_front(Notice {
            text,
            error,
            at: Instant::now(),
        });
        self.ops.truncate(24)
    }
    pub fn show_palette(&mut self) {
        self.palette_opened = self.animation().then(Instant::now);
        self.modal = Some(Dialog::Palette(String::new(), 0));
    }
    pub fn mouse(&self) -> bool {
        self.prefs.mouse && !self.options.no_mouse
    }
    pub fn animation(&self) -> bool {
        self.prefs.animation && !self.options.no_animation
    }
    pub fn selected(&self) -> Option<&Instance> {
        self.name.as_ref().and_then(|n| {
            self.data
                .instances
                .iter()
                .find(|i| i.name.eq_ignore_ascii_case(n))
        })
    }
    pub fn status(&self, i: &Instance) -> Status {
        self.data
            .app(&i.name)
            .map(|m| m.status)
            .unwrap_or(Status::Unknown)
    }
    pub fn rows(&self) -> Vec<(String, Option<String>)> {
        let mut rows = vec![];
        let mut list = self.data.instances.iter().collect::<Vec<_>>();
        match self.sort {
            1 => list.sort_by_key(|i| std::cmp::Reverse(i.created_at)),
            2 => list.sort_by_key(|i| i.runtime.as_str()),
            _ => {}
        }
        let matching = |s: &str| s.to_lowercase().contains(&self.filter.to_lowercase());
        for i in list {
            if self.screen == Screen::Services {
                // Preserve the selected parent even before it owns a service.
                if i.deployment.services.is_empty() && !self.running_only && matching(&i.name) {
                    rows.push((i.name.clone(), None));
                }
                for s in &i.deployment.services {
                    let k = s.spec.kind.name();
                    if (matching(&i.name) || matching(k) || matching(s.spec.kind.provider().title))
                        && (!self.running_only
                            || self
                                .data
                                .service(&i.name, k)
                                .is_some_and(|m| m.status == Status::Running))
                    {
                        rows.push((i.name.clone(), Some(k.into())))
                    }
                }
            } else if (matching(&i.name)
                || matching(&i.runtime)
                || matching(i.framework.as_deref().unwrap_or_default()))
                && (!self.running_only || self.status(i) == Status::Running)
            {
                rows.push((i.name.clone(), None))
            }
        }
        rows
    }
    pub fn keys(&self) -> Vec<String> {
        let mut keys = std::collections::BTreeSet::new();
        if let Some(i) = self.selected() {
            keys.extend(i.environment.keys().cloned());
            keys.extend(i.keys.iter().cloned());
        }
        keys.extend(self.edits.keys().cloned());
        keys.into_iter()
            .filter(|k| k.to_lowercase().contains(&self.filter.to_lowercase()))
            .collect()
    }
    pub fn select_row(&mut self, row: usize) {
        if matches!(
            self.screen,
            Screen::Applications | Screen::Services | Screen::Dashboard
        ) {
            let rows = self.rows();
            self.row = row.min(rows.len().saturating_sub(1));
            if let Some((n, k)) = rows.get(self.row) {
                self.name = Some(n.clone());
                self.service = k.clone()
            }
        } else {
            self.row = row
        }
        self.app_scroll = 0;
    }
    pub fn navigate(&mut self, delta: isize) {
        if self.sidebar {
            self.nav = index(self.nav, delta, SCREENS.len());
            return;
        }
        let len = match self.screen {
            Screen::Environment => self.keys().len(),
            Screen::Settings => crate::settings::LABELS.len(),
            _ => self.rows().len(),
        };
        self.select_row(index(self.row, delta, len))
    }
    pub fn sync(&mut self, s: Arc<Snapshot>) {
        let old_operation = self.selected().map(|i| i.deployment.operation.clone());
        self.data = s;
        let h = &self.data.host;
        if let Some(n) = h.cpu {
            self.cpu.push_back(n.max(0.) as u64);
            if self.cpu.len() > 120 {
                self.cpu.pop_front();
            }
        }
        if let Some(n) = h.memory.zip(h.memory_total).filter(|(_, t)| *t > 0) {
            self.ram.push_back(n.0.saturating_mul(100) / n.1);
            if self.ram.len() > 120 {
                self.ram.pop_front();
            }
        }
        let old = self.name.clone();
        if self.selected().is_none()
            && !(matches!(
                self.screen,
                Screen::Home | Screen::Intelligence | Screen::Patches
            ) && self.name.is_some())
        {
            if !self.checked && self.name.is_some() {
                self.notify(
                    "Instance not found. Select a saved application.".into(),
                    true,
                )
            }
            self.name = self.data.instances.first().map(|i| i.name.clone());
        }
        let first = !self.checked;
        self.checked = true;
        let changed = old_operation.as_ref() != self.selected().map(|i| &i.deployment.operation);
        if changed && self.screen == Screen::Environment {
            self.modal = None;
            self.edits.clear();
            self.generated.clear();
        }
        if first
            || old != self.name
            || changed && matches!(self.screen, Screen::Environment | Screen::Logs)
        {
            self.enter(self.screen)
        }
        if matches!(
            self.screen,
            Screen::Applications | Screen::Services | Screen::Dashboard
        ) {
            let rows = self.rows();
            let row = rows
                .iter()
                .position(|(n, k)| self.name.as_ref() == Some(n) && *k == self.service)
                .or_else(|| rows.iter().position(|(n, _)| self.name.as_ref() == Some(n)))
                .unwrap_or(0);
            if row != self.row
                || rows
                    .get(row)
                    .is_some_and(|(n, k)| Some(n) != self.name.as_ref() || *k != self.service)
            {
                self.select_row(row)
            }
        }
        if self.screen == Screen::Environment {
            self.row = self.row.min(self.keys().len().saturating_sub(1))
        }
        let inst = self.selected().cloned();
        self.resources.update(&self.data, inst.as_ref());
    }
    pub fn enter(&mut self, s: Screen) {
        let was = self.screen;
        if was == Screen::Logs {
            self.logs.close()
        }
        if was == Screen::Environment
            && (s != was
                || self.selected().map(|i| &i.deployment.operation) != self.changes_for.as_ref())
        {
            self.edits.clear();
            self.generated.clear();
            self.changes_for = None
        }
        self.reveal = None;
        self.filter.clear();
        if s != was {
            self.running_only = false;
        }
        self.row = 0;
        self.app_scroll = 0;
        self.sidebar = false;
        self.screen = s;
        self.nav = s as usize;
        if !matches!(s, Screen::Services | Screen::Logs | Screen::Resources) {
            self.service = None
        }
        let inst = self.selected().cloned();
        match s {
            Screen::Logs => self.logs.open(inst.as_ref(), self.service.as_deref()),
            Screen::Intelligence => {
                self.chat.history_enabled = self.prefs.history;
                self.chat.open(self.name.as_deref(), self.options.offline)
            }
            Screen::Patches => self
                .patches
                .open(self.name.as_deref(), self.options.offline),
            Screen::Settings => self.reload_settings(),
            Screen::Home => {
                self.chat.home_configure(&self.ai, self.options.offline);
                self.chat.history_enabled = self.prefs.history;
            }
            Screen::Environment => self.changes_for = inst.map(|i| i.deployment.operation),
            Screen::Resources => {
                self.resources.update(&self.data, inst.as_ref());
                self.resources
                    .select(inst.as_ref(), self.service.as_deref());
            }
            _ => {
                let rows = self.rows();
                self.select_row(
                    rows.iter()
                        .position(|(n, _)| Some(n) == self.name.as_ref())
                        .unwrap_or_default(),
                );
            }
        }
    }
    pub fn input(&mut self, kind: Input, value: String) {
        self.modal = Some(Dialog::Input(kind, value))
    }
    pub fn view(&mut self, title: &str, lines: Vec<String>) {
        self.modal = Some(Dialog::View(title.into(), lines, 0))
    }
    pub fn confirm(&mut self, prompt: String, job: Job) {
        self.app_scroll = 0;
        self.modal = Some(Dialog::Confirm(prompt, Box::new(job)))
    }
    pub fn queue(&mut self, job: Job) -> Result<()> {
        ensure!(
            self.busy.is_none() && self.pending.is_none(),
            "Wait for the current operation or cancel with Ctrl+C"
        );
        self.pending = Some(job);
        Ok(())
    }
    pub fn stage_edit(
        &mut self,
        key: String,
        value: Option<String>,
        generated: bool,
    ) -> Result<()> {
        let i = self.selected().context("Select an application")?;
        ensure!(
            self.changes_for.as_ref() == Some(&i.deployment.operation),
            "Instance changed. Reopen Environment"
        );
        capsule_security::key(&key)?;
        ensure!(
            !i.deployment
                .services
                .iter()
                .any(|s| s.bindings.contains_key(&key)),
            "Managed value. Edit its service instead"
        );
        self.generated.retain(|v| v != &key);
        if generated {
            self.generated.push(key.clone())
        }
        self.edits.insert(key, value);
        Ok(())
    }
    pub fn import_env(&mut self, v: Values) -> Result<()> {
        if let Some(w) = &mut self.wizard {
            w.values.extend(v)
        } else {
            for k in v.keys() {
                ensure!(
                    self.selected().is_some_and(|i| !i
                        .deployment
                        .services
                        .iter()
                        .any(|s| s.bindings.contains_key(k))),
                    "Cannot import managed variable {k}"
                );
            }
            for (k, v) in v {
                self.stage_edit(k, Some(v), false)?
            }
        }
        self.note("Values imported. Review before applying.");
        Ok(())
    }
}
