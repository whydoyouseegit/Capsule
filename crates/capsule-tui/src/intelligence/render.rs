use super::{ACTIONS, Chat, Mode, providers};
use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::{Constraint::*, Layout, Rect},
    style::{Color, Stylize},
    text::Line,
    widgets::Paragraph,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

type Lines = Vec<Line<'static>>;

fn wrap(s: &str, width: usize) -> Vec<&str> {
    let mut result = Vec::new();
    for row in s.split('\n') {
        let mut start = 0;
        let mut cols = 0;
        for (i, g) in row.grapheme_indices(true) {
            let next = g.width();
            if i > start && cols + next > width.max(1) {
                result.push(&row[start..i]);
                start = i;
                cols = 0;
            }
            cols += next;
        }
        result.push(&row[start..]);
    }
    result
}

// Keep prose readable without changing the exact layout of code or the editor.
fn prose(s: &str, width: usize) -> Vec<&str> {
    let mut result = Vec::new();
    for mut row in s.split('\n') {
        let mut start = 0;
        let mut cols = 0;
        let mut boundary = None;
        for (i, glyph) in row.grapheme_indices(true) {
            let next = glyph.width();
            if cols + next > width.max(1) && i > start {
                let end = if glyph.trim().is_empty() {
                    i
                } else {
                    boundary.unwrap_or(i)
                };
                result.push(row[start..end].trim_end());
                start = end;
                cols = row[start..i].width();
                boundary = None;
            }
            if glyph.trim().is_empty() {
                if i == start {
                    start += glyph.len();
                    continue;
                }
                boundary = Some(i + glyph.len());
            }
            cols += next;
        }
        row = &row[start..];
        if !row.is_empty() || start == 0 {
            result.push(row);
        }
    }
    result
}

pub(super) fn markdown(lines: &mut Lines, raw: &str, t: &Theme, w: usize) {
    let mut fenced = false;
    for row in raw.lines() {
        let line = row.trim_start();
        if let Some(lang) = line.strip_prefix("```") {
            fenced = !fenced;
            if fenced {
                lines.push(format!("  {}", lang.trim()).fg(t.muted).into());
            }
            continue;
        }
        let heading = !fenced && line.starts_with('#');
        let mut color = if fenced {
            t.info
        } else if heading {
            t.accent
        } else {
            t.text
        };
        let text = if heading {
            line.trim_start_matches('#').trim()
        } else {
            row
        };
        if row.starts_with('+') {
            color = t.success
        } else if row.starts_with('-') && (fenced || !row.starts_with("- ")) {
            color = t.error
        } else if row.starts_with("@@") {
            color = t.info
        }
        for part in if fenced {
            wrap(text, w)
        } else {
            prose(text, w)
        } {
            if fenced {
                lines.push(Line::from(part.to_owned()).fg(color).bg(t.surface));
                continue;
            }
            let mut styled = Vec::new();
            for (n, span) in part.split('`').enumerate() {
                if n % 2 == 1 {
                    styled.push(span.to_owned().fg(t.info).bg(t.surface));
                    continue;
                }
                for (i, s) in span.split("**").enumerate() {
                    let mut style = s.to_owned().fg(color);
                    if heading || i % 2 == 1 {
                        style = style.bold()
                    }
                    if s.split_once(':').is_some_and(|(path, line)| {
                        path.contains('.') && line.starts_with(|c: char| c.is_ascii_digit())
                    }) {
                        style = style.fg(t.info)
                    }
                    styled.push(style);
                }
            }
            lines.push(Line::from(styled));
        }
    }
}

fn label(title: &str, value: impl Into<String>, color: Color, t: &Theme) -> Line<'static> {
    Line::from(vec![
        format!(" {title:<10}").fg(t.secondary),
        value.into().fg(color),
    ])
}

impl Chat {
    fn hints(&self, narrow: bool) -> &'static str {
        if self.busy() {
            return "Esc / Ctrl+C  Cancel";
        }
        if self.preview.is_some() {
            return "Y  Send reviewed context   N  Cancel   PgUp/Dn  Scroll";
        }
        if self.name.is_none() && self.mode == Mode::Browse {
            return "F Saved failures   H History   P Provider   M Model";
        }
        match self.mode {
            Mode::Compose if narrow => "Enter Review   Ctrl+J New line   Esc Back",
            Mode::Compose => {
                "Enter  Review   Ctrl+J / Alt+Enter  New line   Up/Down  History   Esc  Back"
            }
            Mode::Providers | Mode::Actions | Mode::Models => {
                "Up/Down  Navigate    Enter  Select    Esc  Cancel"
            }
            Mode::Clear => "Y  Clear conversation   Esc  Cancel",
            Mode::Model => "Enter  Choose model   Esc  Cancel",
            _ if self.logs.is_some() => "Enter  Edit question   X  Detach logs",
            _ if narrow => "I Ask  A Actions  P Provider  M Model  X Clear  F Failures",
            _ => {
                "I Ask   A Actions   P Provider   M Model   L List models   H History   X Clear   F Failures"
            }
        }
    }
    fn panel(&self, t: &Theme) -> Lines {
        let mut info = vec![
            Line::from(" Conversation").fg(t.text).bold(),
            label(
                "Access",
                if providers::local(&self.config) {
                    "Loopback"
                } else {
                    "External"
                },
                t.info,
                t,
            ),
            label(
                "History",
                if self.history_enabled {
                    "Stored locally"
                } else {
                    "Session only"
                },
                t.text,
                t,
            ),
            label("Turns", self.turns.len().to_string(), t.text, t),
        ];
        if let Some(p) = &self.preview {
            info.push(Line::from(" Disclosure").fg(t.accent).bold());
            info.push(label(
                "Size",
                format!("{} bytes", p.ctx.text.len()),
                t.text,
                t,
            ));
            info.push(label("Log lines", p.ctx.log_lines.to_string(), t.text, t));
            info.push(label(
                "Redacted",
                p.ctx.redactions.to_string(),
                t.warning,
                t,
            ));
            info.push(Line::from(" Files").fg(t.text).bold());
            info.extend(
                p.ctx
                    .files
                    .iter()
                    .map(|s| format!(" {s}").fg(t.secondary).into()),
            );
        } else {
            info.push(Line::default());
            info.push(Line::from(" Token budget").fg(t.accent).bold());
            if let Ok(session) = self.session.try_lock() {
                info.push(label(
                    "Requests",
                    format!("{} / {}", session.requests, self.config.max_requests),
                    t.text,
                    t,
                ));
                info.push(label(
                    "Budget*",
                    format!("{} / {}", session.spent, self.config.session_budget),
                    t.text,
                    t,
                ));
            }
            info.push(label(
                "Context",
                format!("{} est.", self.config.context_limit),
                t.text,
                t,
            ));
            info.push(" *Includes estimates".fg(t.muted).into());
            info.push(Line::default());
            info.push(Line::from(" Quick actions   [A]").fg(t.accent).bold());
            for (a, _) in ACTIONS {
                info.push(format!(" {a}").fg(t.secondary).into());
            }
        }
        info
    }

    fn body(&mut self, area: Rect, t: &Theme) -> Lines {
        let w = area.width as usize;
        let h = area.height as usize;
        let mut lines = Vec::new();

        if self.mode == Mode::Clear {
            lines.push(Line::from("Clear this conversation?").fg(t.warning).bold());
            let note = if self.history_enabled {
                "This erases the selected application's saved chat. Usage records and patches are retained."
            } else {
                "Only in-memory turns are cleared. Saved history stays untouched."
            };
            markdown(&mut lines, note, t, w);
            return lines;
        }
        if matches!(self.mode, Mode::Providers | Mode::Actions | Mode::Models) {
            let (title, items) = match self.mode {
                Mode::Actions => (
                    "Quick actions",
                    ACTIONS
                        .iter()
                        .map(|(a, _)| a.to_string())
                        .collect::<Vec<_>>(),
                ),
                Mode::Models => ("Model for this conversation", self.models.clone()),
                _ => (
                    "Provider for this conversation",
                    self.providers()
                        .into_iter()
                        .map(|k| k.title().to_string())
                        .collect(),
                ),
            };
            lines.push(title.fg(t.accent).bold().into());
            let skip = (self.menu + 2).saturating_sub(h);
            for (i, item) in items.into_iter().enumerate().skip(skip).take(h) {
                let row = if i == self.menu {
                    Line::from(format!(" > {item}"))
                        .fg(t.accent)
                        .bg(t.elevated)
                        .bold()
                } else {
                    Line::from(format!("   {item}")).fg(t.secondary)
                };
                lines.push(row);
            }
            return lines;
        }
        if let Some(p) = &self.preview {
            let target = p
                .config
                .endpoint
                .as_deref()
                .unwrap_or_else(|| p.config.provider.title());
            let heading = format!(
                "Review before sending to {target}\n{} files / {} log lines / {} estimated tokens / {} redactions",
                p.ctx.files.len(),
                p.ctx.log_lines,
                p.ctx.estimated_tokens,
                p.ctx.redactions
            );
            lines.extend(
                wrap(&heading, w)
                    .iter()
                    .map(|v| Line::from(v.to_string()).fg(t.warning).bold()),
            );
            lines.push(Line::default());
            lines.extend(
                wrap(&p.payload, w)
                    .iter()
                    .map(|v| Line::from(v.to_string()).fg(t.secondary)),
            );
        } else {
            if self.turns.is_empty() && !self.busy() {
                lines.push("Project conversation".fg(t.accent).bold().into());
                let intro = if self.name.is_none() {
                    "Select a project in Applications or press F for saved failures. No conversation is sent from this history view."
                } else if self.config.enabled {
                    "Ask about the code, infrastructure or an error. Review the filtered context before every request."
                } else {
                    "AI is disabled. Choose a provider for this session with P or open Settings to configure Intelligence."
                };
                markdown(&mut lines, intro, t, w);
                lines.push(Line::default());
                lines.push("Try a question".fg(t.info).into());
                markdown(
                    &mut lines,
                    "Which file starts the server?\nHow are the managed services connected?",
                    t,
                    w,
                );
            }
            for turn in &self.turns {
                lines.push(Line::default());
                lines.push("You".fg(t.accent).bold().into());
                lines.extend(
                    prose(&turn.question, w)
                        .iter()
                        .map(|v| Line::from(v.to_string()).fg(t.secondary)),
                );
                lines.push(Line::default());
                lines.push(Line::from(vec![
                    "Intelligence  ".fg(t.info).bold(),
                    turn.usage.clone().fg(t.muted),
                ]));
                markdown(&mut lines, &turn.answer, t, w);
                markdown(&mut lines, &turn.details, t, w);
            }
            if !self.draft.is_empty() {
                lines.push(Line::from("Draft / waiting for validation").fg(t.warning));
                markdown(&mut lines, &self.draft, t, w);
            }
        }
        self.limit = lines.len().saturating_sub(h);
        self.scroll = self.scroll.min(self.limit);
        let start = if self.preview.is_some() {
            self.scroll
        } else {
            self.limit - self.scroll
        };
        lines.into_iter().skip(start).take(h).collect()
    }
    pub fn render(&mut self, f: &mut Frame<'_>, area: Rect, t: &Theme) {
        if let Some(menu) = &self.picker {
            return menu.render(f, area, t);
        }
        if area.is_empty() {
            return;
        }
        let entry = if self.mode == Mode::Model {
            &self.model
        } else {
            &self.prompt
        };
        let input_width = (area.width as usize).saturating_sub(3);
        let draw_input = matches!(self.mode, Mode::Model | Mode::Compose);
        let height = if draw_input {
            wrap(&entry.text, input_width).len().clamp(1, 5) as u16
        } else {
            0
        };
        let [title, content, status, input, footer] =
            Layout::vertical([Length(1), Min(1), Length(1), Length(height), Length(1)]).areas(area);
        let name = self.name.as_deref().unwrap_or("All conversations");
        let model = if self.config.model.is_empty() {
            "Default"
        } else {
            &self.config.model
        };
        let provider = self.config.provider.title();
        let state = if self.config.enabled { "" } else { " (off)" };
        let heading = Line::from(vec![
            format!(" {name}  ").fg(t.accent).bold(),
            format!("{provider}{state}").fg(t.text),
            format!(" / {model}").fg(t.secondary),
        ]);
        f.render_widget(heading.bg(t.surface), title);
        let aside = if content.width >= 102 { 32 } else { 0 };
        let [body, side] = Layout::horizontal([Min(0), Length(aside)]).areas(content);
        if aside > 0 {
            f.render_widget(Paragraph::new(self.panel(t)).bg(t.surface), side);
        }
        f.render_widget(Paragraph::new(self.body(body, t)), body);
        let notice = if let Some(task) = &self.task {
            task.label.fg(t.info)
        } else if !self.note.is_empty() {
            self.note.as_str().fg(t.warning)
        } else if let Some(ref p) = self.preview {
            if providers::local(&p.config) {
                "Local model / review filtered data before approval".fg(t.info)
            } else {
                "External request / check for sensitive data before approving".fg(t.warning)
            }
        } else if self.logs.is_some() {
            "Logs attached / review before sending".fg(t.warning)
        } else if self.mode == Mode::Model {
            "Model ID for this session".fg(t.info)
        } else if self.mode == Mode::Compose {
            "Question".fg(t.accent)
        } else if self.scroll > 0 {
            "End  Return to latest answer".fg(t.info)
        } else {
            "Read-only chat / proposals require review".fg(t.muted)
        };
        f.render_widget(Line::from(notice), status);
        if draw_input && !input.is_empty() {
            let entry = if self.mode == Mode::Model {
                &self.model
            } else {
                &self.prompt
            };
            let cursor = if t.ascii { "|" } else { "▏" };
            let shown = format!(
                "{}{}{}",
                &entry.text[..entry.cursor],
                cursor,
                &entry.text[entry.cursor..]
            );
            let rows = wrap(&shown, input_width);
            let caret = wrap(&shown[..entry.cursor + cursor.len()], input_width).len();
            let start = caret.saturating_sub(input.height as usize);
            let lines = rows
                .into_iter()
                .enumerate()
                .skip(start)
                .take(input.height as usize)
                .map(|(i, row)| {
                    Line::from(vec![
                        if i == 0 {
                            ">  ".fg(t.accent)
                        } else {
                            "   ".fg(t.muted)
                        },
                        row.fg(t.text),
                    ])
                })
                .collect::<Vec<_>>();
            f.render_widget(Paragraph::new(lines).bg(t.elevated), input);
        }
        f.render_widget(
            Line::from(self.hints(area.width < 84)).fg(t.secondary),
            footer,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    #[test]
    fn prose_wraps_at_spaces_without_splitting_graphemes() {
        assert_eq!(
            prose("node version requirement", 13),
            ["node version", "requirement"]
        );
        assert_eq!(prose("a\u{301}bcdef", 3), ["a\u{301}bc", "def"]);
        assert_eq!(prose("a 界界\n\nb", 3), ["a", "界", "界", "", "b"]);
        assert_eq!(wrap("   code", 4), ["   c", "ode"]);
    }
    #[test]
    fn chat_overview_is_inert_and_handles_tiny_frames() -> anyhow::Result<()> {
        let theme = crate::theme::load("capsule-dark", "truecolor", true, false)?;
        let mut c = Chat {
            name: Some("demo".into()),
            ..Chat::default()
        };
        for (w, h) in [(1, 1), (24, 5), (100, 28), (132, 40)] {
            let mut term = Terminal::new(TestBackend::new(w, h))?;
            term.draw(|f| {
                c.render(f, f.area(), &theme);
                c.render(f, Rect::default(), &theme);
            })?;
        }
        assert!(!c.busy());
        c.analyze_logs("attached".into());
        assert!(c.editing());
        assert!(!c.busy());
        c.cancel();
        assert!(!c.editing());
        Ok(())
    }
}
