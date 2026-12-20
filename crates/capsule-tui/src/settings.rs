use crate::{
    actions::Job,
    app::{App, SCREENS},
    forms::{Dialog, Input, bytes},
    theme,
};
use anyhow::{Context, Result, ensure};
use capsule_ai::{ALL, Config};
use capsule_core::store;

pub const PROVIDER: usize = 16;
pub const LABELS: [&str; 36] = [
    "Startup screen",
    "Open browser",
    "Confirm stops",
    "Theme",
    "Color depth",
    "ASCII mode",
    "Icons",
    "Animations",
    "Mouse",
    "Refresh (ms)",
    "Density",
    "Memory limit",
    "CPU cores",
    "Readiness (s)",
    "Skip Docker cache",
    "AI enabled",
    "Provider",
    "Model",
    "Context tokens",
    "Timeout (s)",
    "Recovery attempts",
    "Local only",
    "Chat history",
    "Stream output",
    "Cache location",
    "Current size",
    "Maximum size",
    "Prune on UI startup",
    "Prune cache now",
    "Context preview",
    "Sensitive data",
    "Version",
    "Platform",
    "System diagnostics",
    "Show mascot",
    "No-argument startup",
];
fn switch(v: bool) -> String {
    if v { "On" } else { "Off" }.into()
}
fn automatic(s: &str) -> String {
    if s.is_empty() {
        "Project default".into()
    } else {
        s.into()
    }
}
impl App {
    pub fn reload_settings(&mut self) {
        if let Ok(root) = crate::intelligence::worker::home()
            && let Ok(ai) = Config::read(&root)
        {
            self.ai = ai
        }
    }
    pub fn settings_rows(&self) -> Vec<String> {
        let p = &self.prefs;
        let a = &self.ai;
        let values = vec![
            p.screen.clone(),
            switch(p.open_browser),
            switch(p.confirm_stop),
            p.theme.clone(),
            p.colors.clone(),
            switch(p.ascii),
            p.icon_mode().name().into(),
            switch(self.animation()),
            switch(self.mouse()),
            p.refresh_ms.to_string(),
            if p.compact { "Compact" } else { "Comfortable" }.into(),
            automatic(&p.memory),
            automatic(&p.cpu),
            p.timeout
                .map(|v| v.to_string())
                .unwrap_or("Project default".into()),
            switch(p.no_cache),
            switch(a.enabled),
            a.provider.title().into(),
            if a.model.is_empty() {
                "Provider default".to_owned()
            } else {
                a.model.clone()
            },
            a.context_limit.to_string(),
            a.timeout.to_string(),
            p.attempts.to_string(),
            switch(a.local_only || self.options.offline),
            switch(p.history),
            switch(a.stream),
            store::root()
                .map(|r| r.join("cache-v2").display().to_string())
                .unwrap_or_default(),
            bytes(self.cache_bytes),
            format!("{} MiB / 30 days", self.cache_limit),
            switch(p.prune),
            "Review unused entries".into(),
            "Always before sending".into(),
            "Masked by default".into(),
            format!(
                "Capsule {}   MIT   {}",
                env!("CARGO_PKG_VERSION"),
                if cfg!(debug_assertions) {
                    "debug"
                } else {
                    "release"
                }
            ),
            format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH),
            "Run checks".into(),
            switch(p.mascot),
            if p.classic {
                "Classic help"
            } else {
                "Interactive"
            }
            .into(),
        ];
        values
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                format!(
                    "{:<12} {:<23} {v}",
                    match i {
                        0..=2 | 35 => "General",
                        3..=10 | 34 => "Appearance",
                        11..=14 => "Docker",
                        15..=23 => "AI",
                        24..=28 => "Cache",
                        29..=30 => "Privacy",
                        _ => "About",
                    },
                    LABELS[i]
                )
            })
            .collect()
    }
    pub fn change_theme(&mut self, name: &str) -> Result<()> {
        let ascii = self.prefs.ascii
            || std::env::var_os("CAPSULE_ASCII").is_some()
            || std::env::var("TERM").as_deref() == Ok("dumb");
        self.theme = theme::load(name, &self.prefs.colors, ascii, self.options.no_color)?;
        self.theme.icons = self.prefs.icon_mode().resolved(ascii);
        self.prefs.theme = name.to_owned();
        Ok(())
    }
    pub fn preview(&mut self) {
        let n = self
            .themes
            .iter()
            .position(|v| v == &self.prefs.theme)
            .unwrap_or_default();
        self.modal = Some(Dialog::Themes(n, self.prefs.theme.clone()))
    }
    pub fn save_prefs(&mut self) -> Result<()> {
        self.prefs.save()?;
        self.note("Preferences saved");
        Ok(())
    }
    fn save_ai(&mut self, mut a: Config) -> Result<()> {
        a.use_key |= a.provider.needs_key();
        let root = store::root()?.join("intelligence");
        ensure!(
            !root.try_exists()? || !capsule_security::is_link(&std::fs::symlink_metadata(&root)?),
            "Invalid AI storage path"
        );
        a.save(&root)?;
        self.ai = a;
        self.note("AI settings saved. Use cap ai setup for credentials and endpoints.");
        Ok(())
    }
    pub fn set_text(&mut self, n: usize, value: String) -> Result<()> {
        let mut a = self.ai.clone();
        match n {
            9 => {
                let v = value.parse()?;
                ensure!((500..=10000).contains(&v), "Choose 500–10000 ms");
                self.prefs.refresh_ms = v
            }
            11 => {
                if !value.is_empty() {
                    capsule_security::memory(&value)?;
                }
                self.prefs.memory = value
            }
            12 => {
                if !value.is_empty() {
                    capsule_security::cpu(&value)?;
                }
                self.prefs.cpu = value
            }
            13 => {
                let v = if value.is_empty() {
                    None
                } else {
                    Some(value.parse()?)
                };
                ensure!(
                    v.is_none_or(|v| (1..=300).contains(&v)),
                    "Choose 1–300 seconds"
                );
                self.prefs.timeout = v
            }
            26 => {
                let limit = value.parse()?;
                capsule_core::cache::set_limit_mib(limit)?;
                self.cache_limit = limit;
                self.note("Cache limit saved. Applies on next maintenance.");
                return Ok(());
            }
            17 => {
                a.model = value;
                return self.save_ai(a);
            }
            18 => {
                a.context_limit = value.parse()?;
                return self.save_ai(a);
            }
            19 => {
                a.timeout = value.parse()?;
                return self.save_ai(a);
            }
            20 => {
                let v = value.parse()?;
                ensure!((1..=6).contains(&v), "Choose 1–6 attempts");
                self.prefs.attempts = v
            }
            _ => {}
        }
        self.save_prefs()
    }
    pub fn setting(&mut self) -> Result<()> {
        let n = self.row;
        let p = &mut self.prefs;
        let mut a = self.ai.clone();
        match n {
            0 => {
                let i = SCREENS
                    .iter()
                    .position(|s| s.title().eq_ignore_ascii_case(&p.screen))
                    .unwrap_or_default();
                p.screen = SCREENS[(i + 1) % SCREENS.len()].title().to_lowercase()
            }
            1 => p.open_browser = !p.open_browser,
            2 => p.confirm_stop = !p.confirm_stop,
            3 => {
                self.preview();
                return Ok(());
            }
            4 => {
                p.colors = match p.colors.as_str() {
                    "auto" => "truecolor",
                    "truecolor" => "256",
                    "256" => "16",
                    "16" => "none",
                    _ => "auto",
                }
                .into()
            }
            5 => p.ascii = !p.ascii,
            6 => {
                self.icon_preview();
                return Ok(());
            }
            7 => p.animation = !p.animation,
            8 => p.mouse = !p.mouse,
            10 => p.compact = !p.compact,
            14 => p.no_cache = !p.no_cache,
            9 | 11..=13 | 17..=20 | 26 => {
                let value = match n {
                    9 => p.refresh_ms.to_string(),
                    11 => p.memory.clone(),
                    12 => p.cpu.clone(),
                    13 => p.timeout.map(|v| v.to_string()).unwrap_or_default(),
                    17 => a.model,
                    18 => a.context_limit.to_string(),
                    19 => a.timeout.to_string(),
                    26 => self.cache_limit.to_string(),
                    _ => p.attempts.to_string(),
                };
                self.input(Input::Setting(n), value);
                return Ok(());
            }
            15 => {
                a.enabled = !a.enabled;
                return self.save_ai(a);
            }
            PROVIDER => {
                let i = ALL
                    .iter()
                    .position(|k| *k == a.provider)
                    .context("Unknown provider")?;
                let next = (1..=ALL.len())
                    .map(|n| ALL[(i + n) % ALL.len()])
                    .find(|kind| {
                        *kind != capsule_ai::Kind::Compatible
                            && (!(a.local_only || self.options.offline)
                                || matches!(
                                    kind,
                                    capsule_ai::Kind::Ollama | capsule_ai::Kind::Lmstudio
                                ))
                    })
                    .context("Use cap ai setup to select an endpoint")?;
                return self.save_ai(Config {
                    provider: next,
                    local_only: a.local_only,
                    enabled: false,
                    timeout: a.timeout,
                    context_limit: a.context_limit,
                    stream: a.stream,
                    ..Default::default()
                });
            }
            21 => {
                ensure!(!self.options.offline, "Offline is active");
                a.local_only = !a.local_only;
                return self.save_ai(a);
            }
            22 => p.history = !p.history,
            23 => {
                a.stream = !a.stream;
                return self.save_ai(a);
            }
            27 => p.prune = !p.prune,
            28 => {
                self.confirm("Prune expired, damaged and over-limit snapshots? Active deployments stay intact.".into(),Job::Prune);
                return Ok(());
            }
            33 => return self.queue(Job::Doctor),
            34 => p.mascot = !p.mascot,
            35 => p.classic = !p.classic,
            _ => {
                self.note("Read-only setting");
                return Ok(());
            }
        }
        let name = self.prefs.theme.clone();
        self.change_theme(&name)?;
        self.save_prefs()
    }
}
