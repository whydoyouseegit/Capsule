use super::Choices;
use crate::icons::Icon;

pub(super) struct Command {
    pub name: &'static str,
    pub args: &'static str,
    pub icon: Icon,
    pub description: &'static str,
    pub example: &'static str,
}
macro_rules! catalog {
    ($($name:literal $args:literal $icon:ident $desc:literal $sample:literal),+ $(,)?) => {
        pub(super) const COMMANDS: &[Command] = &[
            $(Command { name:$name, args:$args, icon:Icon::$icon, description:$desc, example:$sample },)+
        ];
    };
}
catalog! {
    "run" "<source> [--path DIR]" Start "Review and launch a project" "/run owner/project",
    "inspect" "<source> [--path DIR]" Search "Inspect a stack and its requirements" "/inspect .",
    "analyze" "<source> [--path DIR]" File "Analyze the project structure" "/analyze . --path api",
    "projects" "" Projects "Browse saved applications" "/projects",
    "services" "[project]" Database "Manage databases and caches" "/services shop",
    "dashboard" "" Dashboard "Open the workspace dashboard" "/dashboard",
    "monitor" "[project]" Cpu "Explore resource history" "/monitor shop",
    "logs" "[project]" Logs "Search and follow container logs" "/logs shop",
    "env" "[project]" Environment "Review environment variables" "/env shop",
    "shell" "[project]" Terminal "Open a container shell" "/shell shop",
    "start" "[project]" Start "Start an application and services" "/start shop",
    "stop" "[project]" Stop "Stop an application and services" "/stop shop",
    "restart" "[project]" Restart "Restart an application" "/restart shop",
    "remove" "[project]" Delete "Review removal and keep data" "/remove shop",
    "open" "[project]" Open "Open the local URL in a browser" "/open shop",
    "doctor" "" Health "Check Docker and the local system" "/doctor",
    "diagnose" "[project]" Search "Investigate an application failure" "/diagnose shop",
    "fix" "[project] [issue]" Fix "Request a reviewable repair" "/fix shop check startup",
    "patches" "[project]" Patch "Inspect and verify proposed changes" "/patches shop",
    "test" "[project]" Test "Review isolated project tests" "/test shop",
    "chat" "[project]" Chat "Choose a project for conversation" "/chat shop",
    "ai" "[setup]" Ai "Review or configure Intelligence" "/ai setup",
    "model" "[model]" Model "Choose a model for this provider" "/model",
    "provider" "[provider]" Provider "Select an inference provider" "/provider ollama",
    "context" "" Context "Inspect the current context" "/context",
    "usage" "" Cpu "Show AI usage and limits" "/usage",
    "cache" "" Cache "Browse cached repositories" "/cache",
    "theme" "[theme]" Theme "Preview or switch theme" "/theme midnight",
    "settings" "" Settings "Edit preferences and defaults" "/settings",
    "history" "" History "Review this session's commands" "/history",
    "clear" "" Clear "Clear the session display" "/clear",
    "menu" "" Menu "Browse screens and quick actions" "/menu",
    "help" "" Help "Show commands and keyboard shortcuts" "/help",
    "exit" "" Exit "Leave running applications intact" "/exit",
}

impl Command {
    pub(super) fn project(&self) -> bool {
        self.args.starts_with("[project]")
    }

    pub(super) fn availability(&self, choices: Choices<'_>) -> Option<&'static str> {
        if matches!(self.name, "fix" | "chat" | "model") && !choices.ai {
            Some("/ai setup")
        } else if matches!(
            self.name,
            "shell" | "start" | "stop" | "restart" | "remove" | "open"
        ) && !choices.docker
        {
            Some("Docker offline")
        } else if self.project()
            && choices.apps.is_empty()
            && choices.selected.is_empty()
            && !matches!(
                self.name,
                "monitor" | "patches" | "services" | "chat" | "diagnose" | "fix"
            )
        {
            Some("No project")
        } else {
            None
        }
    }
}

pub(crate) fn help() -> Vec<String> {
    let mut lines = vec![
        "  /  Commands      @  Mention projects     ?  Shortcuts".into(),
        "  Ctrl+P  Palette    Ctrl+R  Find in history    Ctrl+L  Clear screen".into(),
        "  Enter  Submit      Tab  Complete      Esc  Close suggestions".into(),
        "  Ctrl+J / Alt+Enter / Shift+Enter  New line".into(),
        "  Ctrl+Left / Right  Move by word    Ctrl+Backspace  Delete word".into(),
        "  Ctrl+U  Clear input    Ctrl+C  Cancel or exit".into(),
        "  Ctrl+O  Expand output    Ctrl+Y  Copy output    Ctrl+T  Retry".into(),
        "  PgUp / PgDn  Scroll session    Up / Down  Recall input or navigate".into(),
        String::new(),
        "  @api @web compare the framework and service requirements".into(),
        String::new(),
    ];
    lines.extend(COMMANDS.iter().map(|c| {
        format!(
            "  /{:<32} {}{}",
            format!("{} {}", c.name, c.args),
            c.description,
            if c.args.is_empty() {
                String::new()
            } else {
                format!("    {}", c.example)
            }
        )
    }));
    lines
}

/// Lower scores indicate stronger matches. Exact names and prefixes win over
/// infixes and finally non-contiguous subsequences.
pub(super) fn rank(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let h = haystack.to_lowercase();
    let n = needle.to_lowercase();
    if h == n {
        return Some(0);
    }
    if h.starts_with(&n) {
        return Some(1);
    }
    if let Some(i) = h.find(&n) {
        return Some(2 + i);
    }
    let mut it = h.char_indices();
    let mut end = 0;
    for c in n.chars() {
        end = it.find(|&(_, v)| v == c)?.0;
    }
    Some(10_000 + end)
}
