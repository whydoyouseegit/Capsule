use super::*;
use capsule_core::{Mode as TaskMode, Request, store::Status};
use std::path::PathBuf;

impl App {
    fn target(&mut self, raw: &str) -> Result<String> {
        let name = raw.trim().trim_start_matches('@');
        let i = if name.is_empty() {
            self.selected()
        } else {
            self.data
                .instances
                .iter()
                .find(|i| i.name.eq_ignore_ascii_case(name))
        }
        .context("Select a saved application with @ or /projects.")?;
        let name = i.name.clone();
        self.name = Some(name.clone());
        self.service = None;
        Ok(name)
    }
    fn ask(&mut self, raw: &str, fix: bool) -> Result<()> {
        let mut names = Vec::new();
        for entry in raw.split_whitespace().filter_map(|s| s.strip_prefix('@')) {
            let name = entry.trim_end_matches([',', '?', '.', ':', ';', '!']);
            let i = self
                .data
                .instances
                .iter()
                .find(|i| i.name.eq_ignore_ascii_case(name))
                .context("Unknown project mention. Type @ to select a saved application.")?;
            if !names.contains(&i.name) {
                names.push(i.name.clone())
            }
        }
        if let Some(first) = names.first() {
            self.name = Some(first.clone());
            self.service = None;
            if !fix && raw.split_whitespace().all(|s| s.starts_with('@')) {
                self.home.message(format!("Selected   {first}"), false);
                return Ok(());
            }
        } else if let Some(n) = &self.name {
            names.push(n.clone())
        }
        ensure!(
            self.chat.home_config().enabled,
            "AI is off. Use /ai setup to configure a provider or /inspect . for local analysis."
        );
        self.home.preview_scroll = 0;
        self.chat
            .home_ask(names, raw.to_owned(), self.options.offline, fix)
    }
    fn source_session(&mut self, cmd: &str, args: &str) -> Result<()> {
        if cmd == "run" && args.is_empty() {
            self.begin_wizard();
            return Ok(());
        }
        let (source, path) = if let Some((src, path)) = args.rsplit_once(" --path ") {
            ensure!(!path.is_empty(), "Choose a project subdirectory");
            (src, Some(PathBuf::from(path.trim().trim_matches('"'))))
        } else {
            (args, None)
        };
        let source = source.trim().trim_matches('"');
        let source = if source.is_empty() { "." } else { source };
        ensure!(
            !source.starts_with('-') && !source.contains(" --"),
            "Use /run SOURCE or /run SOURCE --path SUBDIRECTORY. Edit other options with E."
        );
        let req = if cmd == "run" {
            let mut w = Wizard::new(&self.prefs, self.options.offline, vec![]);
            w.source = source.into();
            w.path = path;
            let r = w.request(&self.prefs, false)?;
            self.home.pending = Some(w);
            r
        } else {
            Request {
                mode: TaskMode::Inspect,
                source: source.into(),
                offline: self.options.offline,
                path,
                ..Default::default()
            }
        };
        self.home.scan = Some(cmd.into());
        self.queue(Job::Scan(Box::new(req), Page::Configure))
    }
    pub(super) fn submit_home(&mut self, raw: String) -> Result<()> {
        let text = raw.trim();
        self.home.scroll = 0;
        if text.is_empty() {
            return Ok(());
        }
        if text == "?" {
            return self.submit_home("/help".into());
        }
        let Some(command) = text.strip_prefix('/') else {
            return self.ask(text, false);
        };
        ensure!(
            !text.contains(['\n', '\r', '\0']),
            "Enter one slash command at a time. Pasted commands are never executed together."
        );
        let (cmd, args) = command
            .split_once(char::is_whitespace)
            .map(|(a, b)| (a, b.trim()))
            .unwrap_or((command, ""));
        let cmd = cmd.to_ascii_lowercase();
        let cmd = cmd.as_str();
        let safe = composer::safe_history(text);
        let heading = if safe { clean(text) } else { format!("/{cmd}") };
        if !matches!(
            cmd,
            "run"
                | "inspect"
                | "analyze"
                | "services"
                | "monitor"
                | "logs"
                | "env"
                | "shell"
                | "start"
                | "stop"
                | "restart"
                | "remove"
                | "open"
                | "diagnose"
                | "fix"
                | "test"
                | "patches"
                | "chat"
                | "ai"
                | "theme"
                | "provider"
                | "model"
        ) {
            ensure!(
                args.is_empty(),
                "Unexpected arguments. Use /help to review command syntax."
            )
        }
        if matches!(
            cmd,
            "run" | "inspect" | "analyze" | "doctor" | "diagnose" | "test" | "usage"
        ) {
            self.home.heading = Some(heading.clone());
            self.home.retry = safe.then(|| text.to_string());
            self.home.collapsed = false;
            self.stages.clear()
        }
        let dest = match cmd {
            "projects" => Some(Screen::Applications),
            "settings" => Some(Screen::Settings),
            "dashboard" => Some(Screen::Dashboard),
            "services" => Some(Screen::Services),
            "monitor" => Some(Screen::Resources),
            "logs" => Some(Screen::Logs),
            "env" => Some(Screen::Environment),
            "patches" => Some(Screen::Patches),
            _ => None,
        };
        if let Some(s) = dest {
            if !args.is_empty() {
                if s == Screen::Patches && self.chat.home_patch().is_some_and(|(n, _)| n == args) {
                    self.name = Some(args.into());
                } else {
                    self.target(args)?;
                }
            }
            self.enter(s);
            return Ok(());
        }
        match cmd {
            "home" => (),
            "run" | "inspect" | "analyze" => return self.source_session(cmd, args),
            "menu" => self.show_palette(),
            "help" => self.home.output("Commands", composer::help(), false),
            "clear" => self.home.clear_screen(),
            "exit" => self.exit = true,
            "doctor" => self.queue(Job::Doctor)?,
            "history" => {
                let entries = self
                    .home
                    .composer
                    .history()
                    .iter()
                    .rev()
                    .filter(|s| *s != "/history")
                    .cloned()
                    .collect::<Vec<_>>();
                self.home.output("Session history", entries, false)
            }
            "cache" => {
                let mut lines = vec![format!(
                    "{}  /  {} MiB limit",
                    crate::forms::bytes(self.cache_bytes),
                    self.cache_limit
                )];
                lines.extend(
                    self.catalog
                        .iter()
                        .map(|(r, c)| format!("{r}   {}", c.chars().take(10).collect::<String>())),
                );
                self.home.output("Repository cache", lines, false)
            }
            "usage" => self.queue(Job::Usage)?,
            "context" => self
                .home
                .output("Last context", self.chat.home_last_context(), false),
            "theme" if args.is_empty() => self.preview(),
            "theme" => {
                self.change_theme(args)?;
                self.save_prefs()?
            }
            "provider" if args.is_empty() => self.modal = Some(Dialog::Providers(0)),
            "provider" => {
                let p = self
                    .chat
                    .home_provider_list()
                    .into_iter()
                    .find(|p| p.id() == args || p.title().eq_ignore_ascii_case(args))
                    .context("Unknown or unavailable provider. Use /provider to select one.")?;
                self.chat.home_provider(p)?;
                self.home
                    .message(format!("Provider   {}", p.title()), false)
            }
            "model" if args.is_empty() => {
                if self.chat.home_model_list().is_empty() {
                    self.chat.home_models()?;
                }
                self.home.showing_models = true;
                self.home.composer.set("/model ");
            }
            "model" => {
                self.chat.home_model(args.into())?;
                self.home.message(format!("Model   {args}"), false)
            }
            "ai" if args == "setup" => self.queue(Job::Setup)?,
            "ai" if args.is_empty() => {
                let cfg = self.chat.home_config();
                self.home.output("Intelligence",vec![
                    if cfg.enabled {format!("{}   {}",cfg.provider.title(),cfg.model)}else{"AI is disabled".into()},
                    format!("Context limit   {}    Local only   {}",cfg.context_limit,cfg.local_only||self.options.offline),
                    "/ai setup   Configure access     /provider   Switch     /model   Choose a model".into(),
                ],false)
            }
            "chat" => {
                if !args.is_empty() {
                    self.target(args)?;
                }
                let target = self.name.as_deref().unwrap_or("General");
                self.home.message(
                    if self.chat.home_config().enabled {
                        format!(
                            "{target}   Ask a question below. Context is reviewed before sending."
                        )
                    } else {
                        "Use /ai setup to enable chat.".into()
                    },
                    false,
                );
            }
            "fix" => {
                let mut parts = args.splitn(2, char::is_whitespace);
                let name = parts.next().unwrap_or_default();
                if !name.is_empty() {
                    self.target(name)?;
                }
                ensure!(
                    self.name.is_some(),
                    "Select an application before requesting a fix."
                );
                self.ask(parts.next().unwrap_or("Diagnose the application and propose the smallest reversible repair based on the available evidence."),true)?
            }
            "diagnose" | "test" | "start" | "stop" | "restart" | "open" | "shell" | "remove" => {
                self.target(args)?;
                let i = self.selected().cloned().context("Select an application")?;
                use crate::actions::Op;
                match cmd {
                    "test" => self.discover()?,
                    "diagnose" => self.queue(Job::Diagnose(Box::new(i)))?,
                    "shell" => self.console(false)?,
                    "open" => {
                        ensure!(
                            !self.options.offline && self.status(&i) == Status::Running,
                            "Opening requires a running instance and online mode"
                        );
                        open::that_detached(i.deployment.url())?;
                    }
                    "start" => {
                        ensure!(
                            self.status(&i) != Status::Running,
                            "Application is already running"
                        );
                        self.queue(Job::Control(Box::new(i), None, Op::Start))?
                    }
                    "stop" => self.operation(Op::Stop)?,
                    "restart" => self.operation(Op::Restart)?,
                    "remove" => self.operation(Op::Remove)?,
                    _ => unreachable!(),
                }
            }
            _ => bail!("Unknown command or arguments. Type / for commands or /help for examples."),
        }
        Ok(())
    }
}
