use super::{Patches, lines::Row};
use crate::theme::Theme;
use capsule_patches::Patch;
use ratatui::{
    Frame,
    layout::{Constraint::*, Layout, Rect},
    style::{Color, Stylize},
    text::Line,
    widgets::Paragraph,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

fn score(value: Option<bool>, t: &Theme) -> (&'static str, Color) {
    match value {
        Some(true) => ("Passed", t.success),
        Some(false) => ("Failed", t.error),
        None => ("N/A", t.muted),
    }
}

fn status(p: &Patch, t: &Theme) -> Line<'static> {
    let mut line = Line::default();
    for (name, result) in [("Build", p.build), ("Tests", p.tests), ("HTTP", p.http)] {
        let (word, color) = score(result, t);
        line.push_span(format!(" {name} ").fg(t.secondary));
        line.push_span(format!("{word}  ").fg(color).bold());
    }
    line
}

fn message(f: &mut Frame<'_>, area: Rect, s: &str, t: &Theme, scroll: &mut usize) -> usize {
    let mut rows = Vec::new();
    for line in s.lines() {
        let mut start = 0;
        let mut columns = 0;
        for (i, g) in line.grapheme_indices(true) {
            if i > start && columns + g.width() > area.width as usize {
                rows.push(&line[start..i]);
                start = i;
                columns = 0;
            }
            columns += g.width();
        }
        rows.push(&line[start..])
    }
    let limit = rows.len().saturating_sub(area.height as usize);
    *scroll = (*scroll).min(limit);
    let lines = rows
        .into_iter()
        .skip(*scroll)
        .take(area.height as usize)
        .map(|s| {
            let color = match s.chars().next() {
                Some('+') => t.success,
                Some('-') => t.error,
                Some('@') => t.info,
                _ => t.text,
            };
            Line::from(s).fg(color)
        })
        .collect::<Vec<_>>();
    f.render_widget(Paragraph::new(lines), area);
    limit
}

fn draw_row(
    f: &mut Frame<'_>,
    area: Rect,
    t: &Theme,
    row: &Row,
    side: Option<bool>,
    horizontal: usize,
) {
    let n = |x: Option<usize>| x.map_or_else(|| "    ".into(), |v| format!("{v:>4}"));
    let label = match side {
        None => format!("{} {} {} ", n(row.old), n(row.new), row.prefix()),
        Some(after) => format!(
            "{} {} ",
            n(if after { row.new } else { row.old }),
            row.prefix()
        ),
    };
    let w = (label.len() as u16).min(area.width);
    f.render_widget(
        Line::from(label).fg(row.color(t)).bg(t.surface),
        Rect::new(area.x, area.y, w, 1),
    );
    let code = Rect::new(area.x.saturating_add(w), area.y, area.width - w, 1);
    if !code.is_empty() {
        let paragraph =
            Paragraph::new(row.code(t)).scroll((0, horizontal.min(u16::MAX as usize) as u16));
        f.render_widget(paragraph, code);
    }
}

fn details(p: &Patch) -> String {
    let mut info = format!(
        "Patch       {}\nDeployment  {}\nSource      {}\nTime        {} (Unix)\nStage       {}\nValidation  {}\nVerification {}\n\n{}\n\nAffected files\n{}\n",
        p.id,
        p.instance_id,
        p.source,
        p.timestamp,
        p.stage,
        p.validation,
        p.verification,
        p.proposal.summary,
        p.files.join("\n")
    );
    for s in &p.proposal.evidence {
        info.push_str(&format!("\n- {s}"));
    }
    for r in &p.test_results {
        info.push_str(&format!(
            "\n{} / exit {} / {} ms",
            r.test.command, r.exit_code, r.duration_ms
        ));
    }
    info.push_str("\n\n[ ]  Previous / next patch     , .  Previous / next file\nU  Unified / split when wide   O  Original text\nH L  Horizontal scroll         G  Refresh   F  Saved failures\nA  Apply privately             V  Verify with Docker\nX  Reject proposal             R  Revert private workspace\nE  Export selected             Shift+E  Export applied sequence through selected patch");
    info
}

impl Patches {
    fn hints(&self, wide: bool) -> &'static str {
        if self.busy() {
            return "Esc / Ctrl+C  Cancel";
        }
        if self.review.is_some() {
            return "Y Confirm   N Cancel   PgUp/Dn Scroll";
        }
        if self.original.is_some() || self.details {
            return "Esc  Return to diff   PgUp/Dn  Scroll";
        }
        if self.items.is_empty() {
            return "F Saved failures    G Refresh";
        }
        if !wide {
            return "I Details   [] Patch   ,. File   A Apply   V Verify";
        }
        "I Details  [] Patch  ,. File  U Layout  O Original  A Apply  V Verify  X Reject  R Revert  E Export"
    }
    fn side(&self, f: &mut Frame<'_>, area: Rect, t: &Theme, p: &Patch) {
        if area.is_empty() {
            return;
        }
        let mut lines = vec![
            Line::from(" Review").fg(t.text).bold(),
            Line::from(format!(" {}", p.source)).fg(t.accent),
            Line::from(format!(" {}", p.stage)).fg(t.info),
            Line::default(),
            Line::from(" Files   [, .]").fg(t.text).bold(),
        ];
        let count = (area.height as usize).saturating_sub(6).clamp(1, 10);
        let first = (self.file + 1).saturating_sub(count);
        for (idx, file) in self.files.iter().enumerate().skip(first).take(count) {
            let path = &file.name;
            let name = path.rsplit('/').next().unwrap_or(path);
            let folder = path.strip_suffix(name).unwrap_or_default();
            if !folder.is_empty() && (idx == first || !self.files[idx - 1].name.starts_with(folder))
            {
                lines.push(format!(" {folder}").fg(t.muted).into());
            }
            let width = (area.width as usize).saturating_sub(12);
            let name = console::truncate_str(name, width, "..");
            let mut item = Line::from(vec![
                format!("  {name:<width$} ").fg(t.secondary),
                format!("+{}", file.added).fg(t.success),
                format!(" -{}", file.removed).fg(t.error),
            ]);
            if idx == self.file {
                item = item.bg(t.elevated).bold();
            }
            lines.push(item);
        }
        lines.push(Line::default());
        lines.push(" Patches   [ ]".fg(t.text).bold().into());
        let count = (area.height as usize).saturating_sub(lines.len());
        let first = (self.index + 1).saturating_sub(count);
        for (i, p) in self.items.iter().enumerate().skip(first).take(count) {
            let id = p.id.chars().take(8).collect::<String>();
            let entry = Line::from(format!(" {id}  {}", p.status));
            lines.push(if self.index == i {
                entry.fg(t.accent).bg(t.elevated).bold()
            } else {
                entry.fg(t.secondary)
            });
        }
        f.render_widget(Paragraph::new(lines).bg(t.surface), area);
    }
    fn diff(&mut self, f: &mut Frame<'_>, area: Rect, t: &Theme) {
        if area.height < 2 {
            return;
        }
        let split = area.width >= 96 && !self.unified && self.original.is_none();
        let limit = self.file().map_or(0, |file| {
            if split {
                file.pairs.len()
            } else {
                file.rows.len()
            }
        });
        self.limit = limit.saturating_sub(area.height as usize - 1);
        self.scroll = self.scroll.min(self.limit);
        let Some(file) = self.file() else { return };
        let [title, code] = Layout::vertical([Length(1), Min(0)]).areas(area);
        let label = if self.original.is_some() {
            "Original"
        } else if split {
            "Before / After"
        } else {
            "Unified"
        };
        let heading = Line::from(vec![
            format!(" {label}   ").fg(t.muted),
            file.name.as_str().fg(t.text).bold(),
            format!("    {} / {}", (self.scroll + 1).min(limit), limit).fg(t.muted),
        ]);
        f.render_widget(heading.bg(t.elevated), title);
        let section = |x, y, w| Rect::new(x, y, w, 1);
        for y in 0..code.height {
            let i = self.scroll + y as usize;
            if split {
                let Some((a, b)) = file.pairs.get(i) else {
                    break;
                };
                let w = code.width / 2;
                if let Some(i) = a {
                    draw_row(
                        f,
                        section(code.x, code.y + y, w),
                        t,
                        &file.rows[*i],
                        Some(false),
                        self.horizontal,
                    )
                }
                if let Some(i) = b {
                    draw_row(
                        f,
                        section(code.x + w, code.y + y, code.width - w),
                        t,
                        &file.rows[*i],
                        Some(true),
                        self.horizontal,
                    )
                }
            } else if let Some(row) = file.rows.get(i) {
                let side = self.original.is_some().then_some(false);
                draw_row(
                    f,
                    section(code.x, code.y + y, code.width),
                    t,
                    row,
                    side,
                    self.horizontal,
                )
            } else {
                break;
            }
        }
    }

    pub fn render(&mut self, f: &mut Frame<'_>, area: Rect, t: &Theme) {
        if let Some(menu) = &self.picker {
            return menu.render(f, area, t);
        }
        if area.is_empty() {
            return;
        }
        let [title, reason, checks, body, status_line, footer] = Layout::vertical([
            Length(1),
            Length(1),
            Length(1),
            Min(0),
            Length(1),
            Length(1),
        ])
        .areas(area);
        let name = self.name.as_deref().unwrap_or("Select an instance");
        if let Some(p) = self.items.get(self.index) {
            let plus = self.files.iter().map(|f| f.added).sum::<usize>();
            let minus = self.files.iter().map(|f| f.removed).sum::<usize>();
            let line = Line::from(vec![
                format!(" {name}  ").fg(t.accent).bold(),
                format!("{} / {}  {}  ", self.index + 1, self.items.len(), p.stage).fg(t.text),
                format!("+{plus} ").fg(t.success),
                format!("-{minus}  ").fg(t.error),
                p.id.as_str().fg(t.muted),
            ]);
            f.render_widget(line.bg(t.surface), title);
            f.render_widget(
                Line::from(format!(" {}", p.proposal.summary)).fg(t.secondary),
                reason,
            );
            f.render_widget(status(p, t), checks);
            if let Some(r) = &self.review {
                self.limit = message(f, body, &r.detail, t, &mut self.scroll);
            } else if self.details {
                let info = if self.note.starts_with("Exported ") {
                    format!("{}\n\n{}", self.note, details(p))
                } else {
                    details(p)
                };
                self.limit = message(f, body, &info, t, &mut self.scroll);
            } else {
                let w = if body.width >= 92 { 29 } else { 0 };
                let [side, source] = Layout::horizontal([Length(w), Min(0)]).areas(body);
                self.side(f, side, t, p);
                self.diff(f, source, t);
            }
        } else {
            f.render_widget(
                Line::from(format!(" {name}  /  Patches"))
                    .fg(t.accent)
                    .bold(),
                title,
            );
            if !self.busy() {
                let empty = if self.name.is_some() {
                    "No patches recorded. Open Intelligence to request a proposal."
                } else {
                    "Select a project in Applications or press F for saved failures."
                };
                f.render_widget(Line::from(empty).fg(t.secondary), body);
            }
        }
        let status = if let Some(task) = &self.task {
            task.label.fg(t.info)
        } else if !self.note.is_empty() {
            self.note.as_str().fg(t.warning)
        } else if self.review.is_some() {
            "Explicit confirmation required.".fg(t.warning)
        } else {
            "Private workspace / original files unchanged".fg(t.muted)
        };
        f.render_widget(Line::from(status), status_line);
        f.render_widget(
            Line::from(self.hints(area.width >= 95)).fg(t.secondary),
            footer,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use capsule_context::Redactor;
    use capsule_patches::{Change, Engine, Proposal};
    use ratatui::{Terminal, backend::TestBackend};
    #[test]
    fn preview_without_approval_does_not_apply() -> anyhow::Result<()> {
        let theme = crate::theme::load("capsule-dark", "truecolor", true, false)?;
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("app");
        std::fs::create_dir(&source)?;
        let site = source.join("index.html");
        std::fs::write(&site, "<b>Local</b>")?;
        let db = Engine::new(&temp.path().join("data"), "site")?;
        let proposal = Proposal {
            category: "port_conflict".into(),
            summary: "Update port".into(),
            evidence: vec![],
            changes: vec![Change {
                kind: "update_port".into(),
                target: "port".into(),
                value: "8085".into(),
                original: String::new(),
            }],
            requires_confirmation: true,
        };
        let patch = db.propose(&source, "site", &proposal, &Redactor::new(&[]))?;
        let mut app = Patches {
            name: Some("site".into()),
            items: vec![patch],
            ..Default::default()
        };
        app.choose(0);
        for (w, h) in [(1, 1), (24, 8), (100, 24), (150, 40)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h))?;
            terminal.draw(|f| app.render(f, f.area(), &theme))?;
        }
        assert_eq!(db.get(&app.items[0].id)?.status, "proposed");
        assert!(!source.join("capsule.yaml").exists());
        Ok(())
    }
}
