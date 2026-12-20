use crate::{
    app::{App, SCREENS, Screen},
    forms::{self, Dialog, Input, index},
    wizard::Page,
};
use anyhow::{Context, Result, bail, ensure};
use capsule_core::{
    Request,
    project_tests::TestCommand,
    store::{Instance, Status},
};
use capsule_services::{Kind, Service};
use crossterm::event::{
    KeyCode as K, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Start,
    Stop,
    Restart,
    Remove,
    Purge,
}
pub enum Job {
    Doctor,
    Setup,
    Usage,
    Copy(String),
    Diagnose(Box<Instance>),
    Inspect(Box<Instance>),
    Service(Box<Instance>, Service, bool),
    Control(Box<Instance>, Option<Kind>, Op),
    Shell(Box<Instance>, Option<Kind>, bool),
    Environment(Box<Instance>, crate::app::Deltas, Vec<String>, bool),
    Reveal(Box<Instance>, String),
    Import(PathBuf),
    Discover(String),
    Test(String, Vec<TestCommand>),
    Scan(Box<Request>, Page),
    Launch(Box<Request>, bool),
    Assisted(Box<Request>, bool, bool),
    Prune,
}
impl Job {
    pub fn read_only(&self) -> bool {
        matches!(
            self,
            Self::Doctor
                | Self::Usage
                | Self::Diagnose(_)
                | Self::Inspect(_)
                | Self::Discover(_)
                | Self::Scan(..)
                | Self::Import(_)
                | Self::Reveal(..)
                | Self::Environment(_, _, _, false)
        )
    }
    pub fn title(&self) -> &'static str {
        match self {
            Self::Setup => "Configure Intelligence",
            Self::Copy(..) => "Copy output",
            Self::Usage => "AI usage",
            Self::Doctor => "Check system",
            Self::Diagnose(_) => "Diagnose",
            Self::Inspect(_) => "Inspect",
            Self::Service(..) => "Update services",
            Self::Control(..) => "Lifecycle",
            Self::Shell(..) => "Shell",
            Self::Environment(..) => "Environment",
            Self::Reveal(..) => "Read value",
            Self::Import(_) => "Import file",
            Self::Discover(_) => "Detect tests",
            Self::Test(..) => "Project tests",
            Self::Scan(..) => "Analyze",
            Self::Launch(..) | Self::Assisted(..) => "Launch",
            Self::Prune => "Prune cache",
        }
    }
}
pub const COMMANDS: [(&str, &str); 19] = [
    ("Run new application", "N"),
    ("Open applications", "2"),
    ("Restart selected application", "R"),
    ("Open application logs", "L"),
    ("Connect to selected service", "C"),
    ("Open AI assistant", "A"),
    ("Switch AI provider", "9"),
    ("Change theme", ""),
    ("Run system diagnostics", "D"),
    ("Open settings", "9"),
    ("Keyboard shortcuts", "?"),
    ("View resources", "4"),
    ("Edit environment", "E"),
    ("Review patches", "8"),
    ("Discover project tests", "X"),
    ("Open service list", "3"),
    ("Browse repository cache", ""),
    ("Exit Capsule UI", "Q"),
    ("Home session", "0"),
];
pub fn fuzzy(text: &str, needle: &str) -> bool {
    let s = text.to_lowercase();
    let mut it = s.chars();
    needle
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|c| it.any(|v| v == c))
}
fn key(code: K) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
impl App {
    pub fn palette(&self, q: &str) -> Vec<usize> {
        let mut rows = self.recent.clone();
        for n in 0..COMMANDS.len() {
            if !rows.contains(&n) {
                rows.push(n)
            }
        }
        rows.retain(|i| fuzzy(COMMANDS[*i].0, q));
        rows
    }
    pub fn disabled(&self, n: usize) -> Option<&'static str> {
        if matches!(n, 2 | 3 | 4 | 12 | 14) && self.selected().is_none() {
            Some("select an app")
        } else if n == 4 && self.service.is_none() {
            Some("select a service")
        } else if matches!(n, 2 | 4) && self.data.engine.is_none() {
            Some("engine offline")
        } else {
            None
        }
    }
    fn execute(&mut self, n: usize) -> Result<()> {
        if let Some(reason) = self.disabled(n) {
            bail!("{reason}")
        }
        self.recent.retain(|j| *j != n);
        self.recent.insert(0, n);
        self.recent.truncate(5);
        match n {
            0 => self.begin_wizard(),
            1 => self.enter(Screen::Applications),
            2 => {
                self.enter(Screen::Applications);
                self.operation(Op::Restart)?
            }
            3 => self.enter(Screen::Logs),
            4 => self.console(true)?,
            5 => self.enter(Screen::Intelligence),
            6 => {
                self.enter(Screen::Settings);
                self.row = crate::settings::PROVIDER
            }
            7 => self.preview(),
            8 => self.queue(Job::Doctor)?,
            9 => self.enter(Screen::Settings),
            10 => self.help(),
            11 => self.enter(Screen::Resources),
            12 => self.enter(Screen::Environment),
            13 => self.enter(Screen::Patches),
            14 => self.discover()?,
            15 => self.enter(Screen::Services),
            16 => self.view(
                "Cached repositories",
                if self.catalog.is_empty() {
                    vec!["No repositories cached".into()]
                } else {
                    self.catalog
                        .iter()
                        .map(|(r, s)| format!("{r}   {s}"))
                        .collect()
                },
            ),
            17 => self.exit = true,
            18 => self.enter(Screen::Home),
            _ => {}
        }
        Ok(())
    }
    fn help(&mut self) {
        self.view(
            "Keyboard shortcuts",
            [
                "1–9   Open screen     Tab / Shift+Tab   Switch panel",
                "Ctrl+P   Commands     /   Search     Esc   Back     Q   Quit",
                "Ctrl+C   Cancel operation or exit    Ctrl+U   Clear input",
                "[ / ]   Previous / next application",
                "Applications",
                "N  New     S  Start / stop    R  Restart    O  Browser",
                "Enter  Details    I  Inspect source    X  Project tests",
                "T  Shell   L  Logs   E  Environment   A  Chat    D  Diagnose",
                "F  Running only   B  Sort   Delete  Remove    Shift+P  Purge",
                "Services",
                "N  Add    Delete  Remove    S  Toggle    R  Restart",
                "T  Shell    C  Connect    Enter  Connection    L  Logs",
                "Environment",
                "N  Add    Enter  Edit    G  Generate    Delete  Remove",
                "U  Undo    I  Import   V  Validate   W  Review / apply",
                "H  Sources   Shift+V  Reveal briefly with confirmation",
                "Logs",
                "Shift+A  Analyze selected lines with context review",
                "Settings",
                "Enter  Edit or toggle    D  Diagnostics    Esc  Dashboard",
                "Launch",
                "Tab  Next step    Esc  Back    Y  Confirm the reviewed plan",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        )
    }
    fn instance(&self) -> Result<Box<Instance>> {
        if matches!(self.screen, Screen::Services | Screen::Applications) && self.rows().is_empty()
        {
            bail!("No matching row")
        }
        self.selected()
            .cloned()
            .map(Box::new)
            .context("Select an application first")
    }
    fn kind(&self) -> Result<Option<Kind>> {
        if self.screen != Screen::Services {
            return Ok(None);
        }
        Ok(Some(
            self.service
                .as_deref()
                .context("Select a service")?
                .parse()?,
        ))
    }
    pub(crate) fn operation(&mut self, mut op: Op) -> Result<()> {
        let i = self.instance()?;
        let kind = self.kind()?;
        let status = kind
            .and_then(|k| self.data.service(&i.name, k.name()).map(|m| m.status))
            .unwrap_or_else(|| self.status(&i));
        if op == Op::Start && status == Status::Running {
            op = Op::Stop
        }
        let subject = format!("{} {}", i.name, kind.map(Kind::name).unwrap_or_default());
        let text = match op {
            Op::Remove if kind.is_some() => {
                let spec = i
                    .deployment
                    .services
                    .iter()
                    .find(|s| Some(s.spec.kind) == kind)
                    .context("Select service")?
                    .spec
                    .clone();
                self.confirm(format!("Remove {subject}? Persistent storage is retained. The app container will be replaced."),Job::Service(i,spec,false));
                return Ok(());
            }
            Op::Remove => format!(
                "Remove {} and its containers? Persistent volumes are retained.",
                i.name
            ),
            Op::Purge => {
                ensure!(kind.is_none(), "Purge is only available for applications");
                let volumes = i
                    .deployment
                    .services
                    .iter()
                    .filter_map(|s| s.volume.as_deref())
                    .collect::<Vec<_>>();
                ensure!(!volumes.is_empty(), "No persistent volumes");
                format!(
                    "Permanently remove {} and these volumes?\n{}",
                    i.name,
                    volumes.join("\n")
                )
            }
            _ => format!("{op:?} {subject}?"),
        };
        let job = Job::Control(i, kind, op);
        if op == Op::Start || (!self.prefs.confirm_stop && op == Op::Stop) {
            self.queue(job)?
        } else {
            self.confirm(text, job)
        }
        Ok(())
    }
    pub(crate) fn discover(&mut self) -> Result<()> {
        let name = self.instance()?.name;
        self.queue(Job::Discover(name))
    }
    pub(crate) fn console(&mut self, connect: bool) -> Result<()> {
        let i = self.instance()?;
        let kind = self.kind()?;
        ensure!(!connect || kind.is_some(), "Select a service to connect");
        self.confirm(
            format!(
                "Open {} for {}? Container processes can access their runtime credentials.",
                if connect {
                    "a database client"
                } else {
                    "a shell"
                },
                i.name
            ),
            Job::Shell(i, kind, connect),
        );
        Ok(())
    }
    fn inspect_row(&mut self) -> Result<()> {
        let i = self.instance()?;
        if let Some(k) = self.kind()? {
            let s = i
                .deployment
                .services
                .iter()
                .find(|s| s.spec.kind == k)
                .context("Missing service")?;
            let p = k.provider();
            let mut lines = vec![
                format!("Application   {}", i.name),
                format!("Private host  {}:{}", p.name, p.port),
                format!("Image         {}", s.spec.image()),
                format!("Database      {}", s.spec.database),
                format!(
                    "Volume        {}",
                    s.volume.as_deref().unwrap_or("temporary")
                ),
                "No host port is published.".into(),
                "C  Connect inside the service container".into(),
                "Reveal individual bindings in Environment with Shift+V.".into(),
            ];
            lines.extend(s.bindings.keys().map(|k| format!("{k}   ********")));
            self.view("Connection", lines)
        } else {
            let lines = crate::draw::details(&i, self.data.app(&i.name));
            self.view("Application details", lines)
        }
        Ok(())
    }
    fn env_key(&mut self, k: K) -> Result<()> {
        let i = self.instance()?;
        let env_key = || {
            self.keys()
                .get(self.row)
                .cloned()
                .context("Choose a variable")
        };
        match k {
            K::Char('n') => self.input(Input::EnvKey, String::new()),
            K::Enter => self.input(Input::EnvValue(env_key()?), String::new()),
            K::Char('g') => {
                let k = env_key()?;
                ensure!(
                    capsule_security::can_generate(&k),
                    "This key needs a supplied value"
                );
                self.stage_edit(k, capsule_core::store::generate().into(), true)?
            }
            K::Delete => self.stage_edit(env_key()?, None, false)?,
            K::Char('u') => {
                let key = env_key()?;
                self.edits.remove(&key);
                self.generated.retain(|k| k != &key)
            }
            K::Char('i') => self.input(Input::Import, String::new()),
            K::Char('h') => {
                let key = env_key()?;
                let lines = i
                    .environment
                    .get(&key)
                    .map(|v| v.sources.iter().cloned().collect())
                    .unwrap_or_default();
                self.view(&key, lines)
            }
            K::Char('V') => {
                let key = env_key()?;
                self.confirm(
                    format!("Show saved {key} for 8 seconds? Check screen sharing and scrollback."),
                    Job::Reveal(i, key),
                )
            }
            K::Char('w' | 'v') => {
                ensure!(
                    self.changes_for.as_ref() == Some(&i.deployment.operation),
                    "Instance changed. Reopen Environment"
                );
                let apply = k == K::Char('w');
                let job = Job::Environment(i, self.edits.clone(), self.generated.clone(), apply);
                if apply {
                    ensure!(!self.edits.is_empty(), "No staged changes");
                    let diff = self
                        .edits
                        .iter()
                        .map(|(k, v)| {
                            format!("{} {k}   ********", if v.is_some() { '+' } else { '-' })
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.confirm(format!("Replace the container? Running apps restart. Writable layer resets. Volumes stay attached.\n{diff}"),job)
                } else {
                    self.queue(job)?
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn submit(&mut self, input: Input, v: String) -> Result<()> {
        match input {
            Input::Search => {
                self.filter = v;
                self.select_row(0)
            }
            Input::Source => self.source(v, None)?,
            Input::Field(n) => {
                if let Some(w) = &mut self.wizard {
                    w.fields[n] = v
                }
            }
            Input::EnvKey => self.input(Input::EnvValue(capsule_security::key(&v)?), String::new()),
            Input::WizardKey => self.input(
                Input::WizardValue(capsule_security::key(&v)?),
                String::new(),
            ),
            Input::EnvValue(k) => self.stage_edit(k, Some(v), false)?,
            Input::WizardValue(k) => {
                if let Some(w) = &mut self.wizard {
                    w.values.insert(k, v);
                }
            }
            Input::Import => self.queue(Job::Import(PathBuf::from(v)))?,
            Input::Service { parent, operation } => {
                let i = self.instance()?;
                ensure!(
                    i.name == parent && i.deployment.operation == operation,
                    "Application changed. Select it again before adding a service."
                );
                let spec = Service::parse(&v, &i.name)?;
                ensure!(
                    !i.deployment
                        .services
                        .iter()
                        .any(|s| s.spec.kind == spec.kind),
                    "This service is already configured"
                );
                self.confirm(format!("Add {} to {} with persistent storage? Replaces the app container and keeps its volumes.",spec.image(),i.name),Job::Service(i,spec,true))
            }

            Input::Setting(n) => self.set_text(n, v)?,
        }
        Ok(())
    }
    fn dialog_key(&mut self, d: Dialog, k: KeyEvent) -> Result<()> {
        let delta = match k.code {
            K::Up => -1,
            K::Down => 1,
            _ => 0,
        };
        if k.code == K::Esc {
            if let Dialog::Themes(_, orig) = d {
                self.change_theme(&orig)?;
                if self.options.preview {
                    self.exit = true
                }
            }
            return Ok(());
        }
        match d {
            Dialog::Input(kind, mut value) => {
                if k.code == K::Enter {
                    self.submit(kind, value)?
                } else {
                    forms::edit(&mut value, k);
                    self.input(kind, value)
                }
            }
            Dialog::Confirm(msg, job) => match k.code {
                K::Up | K::Down => {
                    self.app_scroll = self
                        .app_scroll
                        .saturating_add_signed(delta)
                        .min(msg.lines().count().saturating_sub(1));
                    self.modal = Some(Dialog::Confirm(msg, job))
                }
                K::Char('y' | 'Y')
                    if !k
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    if let Job::Control(i, _, Op::Purge) = &*job {
                        self.modal = Some(Dialog::Purge(i.clone(), String::new()))
                    } else {
                        self.queue(*job)?
                    }
                }
                K::Char('n' | 'N') => {}
                _ => self.modal = Some(Dialog::Confirm(msg, job)),
            },
            Dialog::Purge(i, mut v) => {
                if k.code == K::Enter {
                    ensure!(i.name == v, "Name does not match. Purge cancelled");
                    self.queue(Job::Control(i, None, Op::Purge))?
                } else {
                    forms::edit(&mut v, k);
                    self.modal = Some(Dialog::Purge(i, v))
                }
            }
            Dialog::Palette(mut q, mut row) => {
                if k.code == K::Enter {
                    let n = *self.palette(&q).get(row).context("No matching action")?;
                    self.execute(n)?
                } else {
                    if delta != 0 {
                        row = index(row, delta, self.palette(&q).len())
                    } else {
                        forms::edit(&mut q, k);
                        row = 0
                    }
                    self.modal = Some(Dialog::Palette(q, row))
                }
            }
            Dialog::View(title, lines, mut offset) => {
                if !matches!(k.code, K::Enter | K::Char('q')) {
                    offset = offset
                        .saturating_add_signed(match k.code {
                            K::PageDown => 10,
                            K::PageUp => -10,
                            _ => delta,
                        })
                        .min(lines.len().saturating_sub(1));
                    self.modal = Some(Dialog::View(title, lines, offset))
                }
            }
            Dialog::Icons(n) => self.pick_icon(n, delta, k.code)?,
            Dialog::Providers(n) => self.pick_provider(n, delta, k.code)?,
            Dialog::Themes(mut n, original) => {
                if k.code == K::Enter {
                    self.save_prefs()?;
                    if self.options.preview {
                        self.exit = true
                    }
                } else {
                    if delta != 0 {
                        n = index(n, delta, self.themes.len());
                        let name = self.themes[n].clone();
                        if let Err(e) = self.change_theme(&name) {
                            self.notify(e.to_string(), true)
                        }
                    }
                    self.modal = Some(Dialog::Themes(n, original))
                }
            }
        }
        Ok(())
    }
    pub fn paste(&mut self, s: &str) {
        match &mut self.modal {
            Some(Dialog::Input(_, v)) => forms::paste(v, s),
            Some(Dialog::Palette(v, n)) => {
                forms::paste(v, s);
                *n = 0
            }
            None if self.screen == Screen::Home
                && self.wizard.is_none()
                && !self.home.blocked()
                && self.busy.is_none()
                && !self.chat.editing() =>
            {
                self.home.composer.paste(s)
            }
            None if self.screen == Screen::Intelligence && self.wizard.is_none() => {
                self.chat.paste(s)
            }
            _ => {}
        }
    }
    pub fn key(&mut self, k: KeyEvent) -> Result<()> {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let code = k.code;
        let interrupt = code == K::Char('\x03') || ctrl && matches!(code, K::Char('c' | 'C'));
        if interrupt {
            if let Some((_, _, token)) = &self.busy {
                token.cancel();
                self.note("Cancellation requested. Waiting for safe cleanup.")
            } else if self.chat.busy() {
                self.chat.cancel()
            } else if self.patches.busy() {
                self.patches.cancel()
            } else if self.modal.is_none() && self.screen == Screen::Home && self.wizard.is_none() {
                return self.home_key(k);
            } else if self.modal.is_some() {
                self.key(key(K::Esc))?
            } else {
                self.exit = true
            }
            return Ok(());
        }
        if let Some(d) = self.modal.take() {
            return self.dialog_key(d, k);
        }
        if self.reveal.take().is_some() {
            return Ok(());
        }
        if self.screen == Screen::Home && self.wizard.is_none() && !self.sidebar {
            return self.home_key(k);
        }
        if self.busy.is_some() {
            return Ok(());
        }
        if self.wizard.is_some() {
            return self.wizard_key(k);
        }
        if !self.sidebar {
            match self.screen {
                Screen::Intelligence if self.chat.editing() => {
                    self.chat.key(k);
                    return Ok(());
                }
                Screen::Patches if self.patches.editing() => {
                    self.patches.key(k);
                    return Ok(());
                }
                Screen::Logs if self.logs.editing() => {
                    self.logs.key(k);
                    return Ok(());
                }
                Screen::Resources if self.resources.editing() => {
                    self.resources.key(k);
                    return Ok(());
                }
                _ => {}
            }
        }
        match code {
            K::Char('p') if ctrl => self.show_palette(),
            K::Char('0') => self.enter(Screen::Home),
            K::Char('1'..='9') => {
                if let K::Char(n) = code {
                    self.enter(SCREENS[(n as u8 - b'1') as usize])
                }
            }
            K::Tab | K::BackTab => {
                if self.sidebar {
                    self.enter(SCREENS[self.nav])
                } else {
                    self.sidebar = true
                }
            }
            K::Left => self.sidebar = true,
            K::Right if self.sidebar => self.enter(SCREENS[self.nav]),
            K::Esc if self.sidebar => {
                self.sidebar = false;
                self.nav = self.screen as usize
            }
            K::Esc if !self.filter.is_empty() => self.filter.clear(),
            K::Esc => self.enter(Screen::Home),
            K::Char('q' | 'Q') => self.exit = true,
            K::Char('?') => self.help(),
            K::Down | K::Up if self.sidebar => self.navigate(if code == K::Up { -1 } else { 1 }),
            K::Enter if self.sidebar => self.enter(SCREENS[self.nav]),
            _ if self.sidebar => {}
            K::Char('[' | ']') if self.screen != Screen::Patches => {
                let count = self.data.instances.len();
                if count > 0 {
                    let n = self
                        .data
                        .instances
                        .iter()
                        .position(|i| Some(&i.name) == self.name.as_ref())
                        .unwrap_or_default();
                    self.name = Some(
                        self.data.instances
                            [index(n, if code == K::Char('[') { -1 } else { 1 }, count)]
                        .name
                        .clone(),
                    );
                    self.service = None;
                    self.running_only = false;
                    self.enter(self.screen)
                }
            }
            _ if self.screen == Screen::Logs => {
                if code == K::Char('A') {
                    let logs = self.logs.selection();
                    ensure!(!logs.is_empty(), "Select log lines first");
                    self.enter(Screen::Intelligence);
                    self.chat.analyze_logs(logs)
                } else {
                    self.logs.key(k)
                }
            }
            _ if self.screen == Screen::Intelligence => self.chat.key(k),
            _ if self.screen == Screen::Patches => self.patches.key(k),
            _ if self.screen == Screen::Resources => self.resources.key(k),
            K::Down | K::Up => self.navigate(if code == K::Up { -1 } else { 1 }),
            K::PageDown | K::PageUp => self.navigate(if code == K::PageUp { -8 } else { 8 }),
            K::Char('d' | 'D') => {
                if self.selected().is_none()
                    || self.screen == Screen::Settings
                    || self.screen == Screen::Dashboard && self.data.engine.is_none()
                {
                    self.queue(Job::Doctor)?
                } else {
                    self.queue(Job::Diagnose(self.instance()?))?
                }
            }
            _ if self.screen == Screen::Settings => {
                if code == K::Enter {
                    self.setting()?
                }
            }
            K::Char('/') => self.input(Input::Search, self.filter.clone()),
            _ if self.screen == Screen::Environment => self.env_key(code)?,
            K::Char('n' | 'N') | K::Enter
                if self.screen == Screen::Services
                    && (code != K::Enter || self.service.is_none()) =>
            {
                let i = self.instance()?;
                self.input(
                    Input::Service {
                        parent: i.name,
                        operation: i.deployment.operation,
                    },
                    String::new(),
                )
            }
            K::Char('n' | 'N') => self.begin_wizard(),
            K::Char('f') => {
                self.running_only = !self.running_only;
                self.select_row(0)
            }
            K::Char('b') => {
                self.sort = (self.sort + 1) % 3;
                self.select_row(0)
            }
            K::Char('l' | 'L') => self.enter(Screen::Logs),
            K::Char('e' | 'E') => self.enter(Screen::Environment),
            K::Char('a' | 'A') => self.enter(Screen::Intelligence),
            K::Char('s' | 'S') => self.operation(Op::Start)?,
            K::Char('r' | 'R') => self.operation(Op::Restart)?,
            K::Char('o' | 'O') => {
                ensure!(!self.options.offline, "Browser disabled in offline mode");
                let i = self.instance()?;
                ensure!(
                    self.status(&i) == Status::Running,
                    "Select a running instance"
                );
                open::that_detached(i.deployment.url())?
            }
            K::Char('t' | 'T') => self.console(false)?,
            K::Char('c') if self.screen == Screen::Services => self.console(true)?,
            K::Char('i') => self.queue(Job::Inspect(self.instance()?))?,
            K::Char('x') => self.discover()?,
            K::Delete if self.screen != Screen::Dashboard => self.operation(Op::Remove)?,
            K::Char('P') if self.screen == Screen::Applications => self.operation(Op::Purge)?,
            K::Enter if self.screen == Screen::Dashboard => self.enter(Screen::Applications),
            K::Enter => self.inspect_row()?,
            _ => {}
        }
        Ok(())
    }
    pub fn mouse_event(&mut self, m: MouseEvent) -> Result<()> {
        if self.screen == Screen::Home
            && self.modal.is_none()
            && self.wizard.is_none()
            && !self.sidebar
        {
            return self.home_mouse(m);
        }
        let pos = (m.column, m.row).into();
        match m.kind {
            MouseEventKind::ScrollUp => self.key(key(K::Up))?,
            MouseEventKind::ScrollDown => self.key(key(K::Down))?,
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some((_, idx)) = self.hits.palette.iter().find(|(r, _)| r.contains(pos)) {
                    let idx = *idx;
                    match &mut self.modal {
                        Some(Dialog::Palette(_, n))
                        | Some(Dialog::Icons(n))
                        | Some(Dialog::Providers(n)) => *n = idx,
                        Some(Dialog::Themes(n, _)) => {
                            *n = idx;
                            let name = self.themes[idx].clone();
                            self.change_theme(&name)?
                        }
                        _ => {}
                    }
                } else if let Some((_, c)) = self.hits.footer.iter().find(|(r, _)| r.contains(pos))
                {
                    let c = *c;
                    self.key(key(match c {
                        '\n' => K::Enter,
                        '\t' => K::Tab,
                        '\x1b' => K::Esc,
                        _ => K::Char(c),
                    }))?
                } else if self.modal.is_none() && self.busy.is_none() {
                    if let Some((_, row)) = self.hits.rows.iter().find(|(r, _)| r.contains(pos)) {
                        let row = *row;
                        self.sidebar = false;
                        if let Some(w) = &mut self.wizard {
                            w.row = row
                        } else {
                            self.select_row(row)
                        }
                    } else if self.wizard.is_none() {
                        if let Some((_, s)) = self.hits.nav.iter().find(|(r, _)| r.contains(pos)) {
                            let s = *s;
                            self.enter(s)
                        } else if self.hits.body.contains(pos) {
                            self.sidebar = false;
                            if self.screen == Screen::Intelligence && !self.chat.editing() {
                                self.chat.key(key(K::Char('i')))
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}
