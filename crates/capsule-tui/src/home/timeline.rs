use super::*;
use crate::{jobs::Done, wizard::Analysis};
use capsule_context::Redactor;
use ratatui::text::Line;

pub(super) struct Entry {
    pub title: String,
    pub body: Vec<Line<'static>>,
    pub error: bool,
    pub folded: bool,
}
impl Session {
    pub fn clear_screen(&mut self) {
        self.entries.clear();
        self.scroll = 0;
        self.launch_name = None;
        self.heading = None;
    }
    pub(super) fn move_view(&mut self, k: K) {
        self.scroll = self
            .scroll
            .saturating_add_signed(match k {
                K::PageUp => 8,
                K::Up => 1,
                K::PageDown => -8,
                _ => -1,
            })
            .min(self.max_scroll)
    }
    pub(super) fn toggle(&mut self) {
        if let Some(last) = self.entries.back_mut() {
            last.folded = !last.folded
        }
        self.collapsed = !self.collapsed;
        self.scroll = 0;
    }
    pub fn message(&mut self, title: String, error: bool) {
        if self
            .entries
            .back()
            .is_some_and(|e| e.title == title && e.error == error)
        {
            return;
        }
        self.push(title, vec![], error)
    }
    pub(super) fn push(&mut self, title: String, body: Vec<Line<'static>>, error: bool) {
        self.launch_name = None;
        if self.entries.len() >= 64 {
            self.entries.pop_front();
        }
        self.scroll = 0;
        self.entries.push_back(Entry {
            title,
            body,
            error,
            folded: false,
        })
    }
    pub(super) fn output(&mut self, title: &str, mut rows: Vec<String>, error: bool) {
        if rows.is_empty() {
            rows.push("No entries yet.".into())
        }
        let mut budget: usize = 128 * 1024;
        let mut body = Vec::new();
        let data = Redactor::new(&[]).clean(&rows.join("\n"));
        for line in data.lines().take(2000) {
            if line.len() > budget {
                body.push(Line::from("Output limit reached"));
                break;
            }
            budget -= line.len();
            body.push(Line::from(clean(line)))
        }
        self.push(clean(title), body, error)
    }
}
fn overview(a: &Analysis, detail: bool) -> Vec<String> {
    let p = &a.report.project;
    let mut rows = vec![format!(
        "{}   {}   {}   {} files",
        p.name,
        p.framework.as_deref().unwrap_or(&p.language),
        p.runtime(),
        a.files.len()
    )];
    if let Some(c) = &a.report.origin.commit {
        rows.push(format!("Revision     {c}"));
    }
    if let Some(m) = &p.manager {
        rows.push(format!("Manager      {m}"))
    }
    if let Some(port) = p.internal_port {
        rows.push(format!("Port         {port}"))
    }
    for wire in &p.infrastructure {
        let service = wire
            .kind
            .map(|k| k.provider().title)
            .unwrap_or("Unspecified database");
        rows.push(format!("Service      {service}   {:?}", wire.confidence));
        if detail {
            rows.extend(
                wire.evidence
                    .iter()
                    .take(6)
                    .map(|s| format!("             {s}")),
            )
        }
    }
    for (label, v) in [
        ("Install", &p.install),
        ("Build", &p.build),
        ("Start", &p.start),
    ] {
        if let Some(v) = v {
            rows.push(format!("{label:13}{v}"))
        }
    }
    if !p.environment.is_empty() {
        rows.push(format!(
            "Environment  {} detected   {} missing",
            p.environment.len(),
            a.report.missing.len()
        ))
    }
    if !a.report.missing.is_empty() {
        rows.push(format!("Required     {}", a.report.missing.join(", ")))
    }
    if detail {
        for (k, v) in &p.environment {
            rows.push(format!("  {k}   {}   {}", v.requirement, v.state))
        }
        let paths = a
            .files
            .iter()
            .filter(|n| {
                n.ends_with(".py")
                    || n.ends_with(".rs")
                    || n.ends_with(".js")
                    || n.ends_with(".ts")
                    || n.ends_with("index.html")
            })
            .take(10)
            .cloned()
            .collect::<Vec<_>>();
        if !paths.is_empty() {
            rows.push(format!("Source files {}", paths.join(", ")));
        }
        rows.push(format!("Runtime      {}", a.report.runtime_network));
        rows.push(format!("Build        {}", a.report.build_network));
    }
    if !p.runnable {
        rows.push("No automatic start plan. Review the project configuration.".into())
    }
    rows.extend(p.warnings.clone());
    rows
}
impl App {
    pub fn home_result(&mut self, out: &mut Result<Done>, label: &str) -> bool {
        if self.screen != Screen::Home || self.wizard.is_some() {
            return false;
        }
        let mut stages = std::mem::take(&mut self.stages);
        let heading = self.home.heading.take().unwrap_or_else(|| label.to_owned());
        let title = if heading.is_empty() {
            "Execution".to_owned()
        } else if heading != label {
            format!("{heading}    {label}")
        } else {
            heading
        };
        let scan = self.home.scan.take();
        match out {
            Err(e) => {
                self.home.pending = None;
                self.home.review = false;
                stages.push(e.to_string());
                self.home.output(&title, stages, true)
            }
            Ok(Done::View(name, lines)) => {
                stages.append(lines);
                self.home
                    .output(&format!("{name}    {label}"), stages, false)
            }
            Ok(Done::Message(msg)) => {
                stages.push(msg.clone());
                self.home.output(&title, stages, false);
            }
            Ok(Done::Scan(a, _)) => {
                if scan.as_deref() == Some("run") {
                    let Some(w) = &mut self.home.pending else {
                        return false;
                    };
                    let mut lines = crate::wizard::review(a, false, false, w.temporary);
                    // The wizard offers the complete file list before approval.
                    if let Some(pos) = lines.iter().position(|v| v.starts_with("Snapshot ")) {
                        lines.truncate(pos + 1)
                    }
                    stages.extend(lines);
                    for s in &a.report.project.infrastructure {
                        if let Some(k) = s.kind {
                            stages.push(format!(
                                "Detected      {}    {:?}    E to configure",
                                k.provider().title,
                                s.confidence
                            ))
                        }
                    }
                    self.home.output(&title, stages, false);
                    self.home.review = true;
                    self.home.scroll = self
                        .home
                        .entries
                        .back()
                        .map(|e| e.body.len())
                        .unwrap_or_default();
                    return false;
                }
                stages.extend(overview(a, scan.as_deref() == Some("analyze")));
                self.home.output(&title, stages, false)
            }
            Ok(Done::Paths(paths)) => {
                if let Some(mut w) = self.home.pending.take() {
                    w.paths = std::mem::take(paths);
                    w.page(Page::Choose);
                    self.wizard = Some(w);
                } else {
                    self.home.output(
                        "Multiple applications   /   append --path SUBDIRECTORY",
                        paths
                            .iter()
                            .map(|p| clean(&p.display().to_string()))
                            .collect(),
                        false,
                    )
                }
            }
            Ok(Done::Launch(name)) => {
                self.name = Some(name.clone());

                if !stages.is_empty() {
                    self.home.output(&title, stages, false)
                }
                if let Some(w) = self.home.pending.take()
                    && let Some(a) = w.analysis
                {
                    let p = &a.report.project;
                    let services = p
                        .managed
                        .iter()
                        .map(|s| format!("{} {}", s.kind.provider().title, s.version))
                        .collect::<Vec<_>>()
                        .join("   ");
                    let url = p
                        .external_port
                        .map(|port| format!("http://127.0.0.1:{port}"))
                        .unwrap_or_default();
                    self.home.output(
                        &format!("{name} is running"),
                        vec![format!("{url}   {}   {services}", p.runtime())],
                        false,
                    );
                } else {
                    self.home.message(format!("{name} is ready"), false)
                }
                self.home.launch_name = Some(name.clone());
            }
            _ => return false,
        }
        true
    }
    pub(super) fn copy_last(&mut self) -> Result<()> {
        let item = self.home.entries.back().context("No output to copy")?;
        let text = std::iter::once(item.title.clone())
            .chain(item.body.iter().map(ToString::to_string))
            .collect::<Vec<_>>()
            .join("\n");
        self.queue(Job::Copy(text))
    }
}
