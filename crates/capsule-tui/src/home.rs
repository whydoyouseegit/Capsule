//! The interactive session routes user intent into existing typed operations.
mod commands;
pub(crate) mod render;
mod timeline;
use crate::{
    actions::Job,
    app::{App, Screen},
    composer::{self, Choices, Composer, Outcome},
    forms::{Dialog, clean, index},
    icons::Mode,
    wizard::{Page, Wizard},
};
use anyhow::{Context, Result, bail, ensure};
use crossterm::event::{
    KeyCode as K, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use std::collections::VecDeque;
use timeline::Entry;

#[derive(Default)]
pub struct Session {
    pub(crate) composer: Composer,
    entries: VecDeque<Entry>,
    scroll: usize,
    max_scroll: usize,
    collapsed: bool,
    preview_scroll: usize,
    original_theme: Option<String>,
    hits: Vec<(Rect, String)>,
    scan: Option<String>,
    pub(crate) pending: Option<Wizard>,
    review: bool,
    retry: Option<String>,
    launch_name: Option<String>,
    heading: Option<String>,
    showing_models: bool,
    cwd: String,
}

struct Suggestions {
    apps: Vec<(String, String, String, u16)>,
    model: String,
    context: String,
    models: Vec<String>,
    selected: String,
    docker: bool,
    ai: bool,
}
impl Suggestions {
    fn choices<'a>(&'a self, themes: &'a [String]) -> Choices<'a> {
        Choices {
            apps: &self.apps,
            themes,
            models: &self.models,
            selected: &self.selected,
            model: &self.model,
            context: &self.context,
            docker: self.docker,
            ai: self.ai,
        }
    }
}
impl Session {
    pub fn blocked(&self) -> bool {
        self.review
    }
    pub fn new() -> Self {
        Self {
            cwd: std::env::current_dir()
                .map(|p| {
                    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
                    let path = home
                        .as_ref()
                        .and_then(|h| p.strip_prefix(h).ok())
                        .map(|r| std::path::Path::new("~").join(r))
                        .unwrap_or(p);
                    clean(&path.display().to_string())
                })
                .unwrap_or_default(),
            ..Self::default()
        }
    }
}
impl App {
    fn suggestions(&self) -> Suggestions {
        let cfg = self.chat.home_config();
        let apps = self
            .data
            .instances
            .iter()
            .map(|i| {
                (
                    i.name.clone(),
                    i.framework.as_ref().unwrap_or(&i.runtime).clone(),
                    format!("{:?}", self.status(i)),
                    i.deployment.external_port,
                )
            })
            .collect();
        Suggestions {
            apps,
            models: self.chat.home_model_list().to_vec(),
            model: if cfg.enabled {
                cfg.model.clone()
            } else {
                String::new()
            },
            context: self
                .chat
                .home_context()
                .map(|t| format!("~{t} tokens"))
                .unwrap_or_default(),
            selected: self.name.clone().unwrap_or_default(),
            docker: self.data.engine.is_some(),
            ai: cfg.enabled,
        }
    }
    pub fn icon_preview(&mut self) {
        let pos = Mode::ALL
            .iter()
            .position(|v| *v == self.prefs.icon_mode())
            .unwrap_or_default();
        self.modal = Some(Dialog::Icons(pos))
    }
    pub fn pick_icon(&mut self, n: usize, delta: isize, k: K) -> Result<()> {
        if k == K::Enter {
            self.prefs.set_icons(Mode::ALL[n]);
            self.theme.icons = self.prefs.icon_mode().resolved(self.theme.ascii);
            self.save_prefs()
        } else {
            self.modal = Some(Dialog::Icons(index(n, delta, Mode::ALL.len())));
            Ok(())
        }
    }
    pub fn pick_provider(&mut self, n: usize, delta: isize, k: K) -> Result<()> {
        let list = self.chat.home_provider_list();
        if k == K::Enter {
            self.chat
                .home_provider(*list.get(n).context("No providers available")?)?;
            self.home.message(
                format!("Provider   {}", self.chat.home_config().provider.title()),
                false,
            )
        } else {
            self.modal = Some(Dialog::Providers(index(n, delta, list.len())))
        }
        Ok(())
    }
    pub fn home_key(&mut self, k: KeyEvent) -> Result<()> {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let c = k.code;
        if self.chat.home_preview().is_some() {
            match c {
                K::Down | K::PageDown => {
                    self.home.preview_scroll += if c == K::Down { 1 } else { 8 }
                }
                K::Up | K::PageUp => {
                    self.home.preview_scroll = self
                        .home
                        .preview_scroll
                        .saturating_sub(if c == K::Up { 1 } else { 8 })
                }
                K::Char('c' | 'C') if ctrl => self.chat.cancel(),
                _ => {
                    self.home.preview_scroll = 0;
                    self.chat.home_preview_key(k)
                }
            }
            return Ok(());
        }
        let cancel = c == K::Char('\x03') || ctrl && matches!(c, K::Char('c' | 'C'));
        if self.home.review {
            if !cancel
                && k.modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            {
                return Ok(());
            }
            if cancel || matches!(c, K::Esc | K::Char('n' | 'N')) {
                self.home.pending = None;
                self.home.review = false;
                self.home.message("Launch cancelled".into(), false)
            } else if matches!(c, K::Char('y' | 'Y'))
                && k.kind == crossterm::event::KeyEventKind::Press
            {
                let w = self
                    .home
                    .pending
                    .as_ref()
                    .context("Review the project first")?;
                let req = w.request(&self.prefs, true)?;
                self.queue(Job::Launch(Box::new(req), w.browser))?;
                self.home.review = false;
                self.home.scroll = 0;
                self.home.heading = Some("Launch".into());
            } else if matches!(c, K::Char('e' | 'E')) {
                self.wizard = self.home.pending.take();
                self.home.review = false;
                if let Some(w) = &mut self.wizard {
                    w.page(Page::Configure)
                }
            } else if matches!(c, K::Up | K::Down | K::PageUp | K::PageDown) {
                self.home.move_view(c)
            }
            return Ok(());
        }
        if matches!(c, K::PageUp | K::PageDown) {
            self.home.move_view(c);
            return Ok(());
        }
        if ctrl && c == K::Char('o') {
            self.home.toggle();
            return Ok(());
        }
        if ctrl && c == K::Char('y') {
            return self.copy_last();
        }
        if self.busy.is_some() || self.chat.busy() && !self.home.showing_models {
            if c == K::Esc || cancel {
                if let Some((_, _, t)) = &self.busy {
                    t.cancel()
                } else {
                    self.chat.cancel()
                }
            }
            return Ok(());
        }
        if ctrl && c == K::Char('l') {
            self.home.clear_screen();
            return Ok(());
        }
        if ctrl && c == K::Char('p') {
            self.restore_preview()?;
            self.show_palette();
            return Ok(());
        }
        if ctrl && c == K::Char('t') {
            let cmd = self
                .home
                .retry
                .clone()
                .context("No repeatable operation. Review the command history with Ctrl+R.")?;
            return self.submit_home(cmd);
        }
        let s = self.suggestions();
        let out = self.home.composer.edit(k, s.choices(&self.themes));
        self.home_outcome(out)
    }
    fn restore_preview(&mut self) -> Result<()> {
        if let Some(orig) = self.home.original_theme.take() {
            self.change_theme(&orig)?
        }
        Ok(())
    }
    fn home_outcome(&mut self, out: Outcome) -> Result<()> {
        match out {
            Outcome::None => (),
            Outcome::Submit(v) => {
                self.restore_preview()?;
                self.home.showing_models = false;
                if let Err(e) = self.submit_home(v) {
                    self.home.heading = None;
                    return Err(e);
                }
            }
            Outcome::Cancel => {
                self.restore_preview()?;
                self.exit = true
            }
            Outcome::Help => self.submit_home("/help".into())?,
            Outcome::ThemePreview(n) => {
                self.home
                    .original_theme
                    .get_or_insert_with(|| self.prefs.theme.clone());
                self.change_theme(&n)?
            }
            Outcome::ThemeCancel => self.restore_preview()?,
            Outcome::Models => {
                self.chat.home_models()?;
                self.home.showing_models = true;
            }
        }
        Ok(())
    }
    pub fn home_mouse(&mut self, m: MouseEvent) -> Result<()> {
        if !self.home.composer.menu_open() || self.home.review || self.chat.home_preview().is_some()
        {
            if matches!(
                m.kind,
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
            ) {
                let code = if m.kind == MouseEventKind::ScrollUp {
                    K::PageUp
                } else {
                    K::PageDown
                };
                return self.home_key(KeyEvent::new(code, KeyModifiers::NONE));
            }
            if m.kind == MouseEventKind::Down(MouseButton::Left)
                && let Some((_, id)) = self
                    .home
                    .hits
                    .iter()
                    .find(|(r, _)| r.contains((m.column, m.row).into()))
            {
                let cmd = id.clone();
                if let Some(c) = cmd.strip_prefix("key:").and_then(|s| s.chars().next()) {
                    return self.home_key(KeyEvent::new(
                        K::Char(c),
                        if self.home.review {
                            KeyModifiers::NONE
                        } else {
                            KeyModifiers::CONTROL
                        },
                    ));
                }
                if self.busy.is_some()
                    || self.chat.busy()
                    || self.home.review
                    || self.chat.home_preview().is_some()
                {
                    return Ok(());
                }
                if let Some(fill) = cmd.strip_prefix("fill:") {
                    self.home.composer.set(fill);
                    return Ok(());
                }
                return self.submit_home(cmd);
            }
        }
        if self.home.review || self.busy.is_some() || self.chat.home_preview().is_some() {
            return Ok(());
        }
        let s = self.suggestions();
        let out = self.home.composer.mouse(m, s.choices(&self.themes));
        self.home_outcome(out)
    }
}
