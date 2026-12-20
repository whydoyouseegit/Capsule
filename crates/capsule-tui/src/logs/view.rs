use super::{Logs, buffer::LEVELS};
use crate::theme::Theme;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Style, Stylize},
    text::{Line, Span},
    widgets::Paragraph,
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

fn split(text: &str, width: usize, limit: usize) -> Vec<&str> {
    let mut rows = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (offset, cluster) in text.grapheme_indices(true) {
        let size = cluster.width();
        if used + size > width && offset > start {
            rows.push(&text[start..offset]);
            if rows.len() >= limit {
                return rows;
            }
            start = offset;
            used = 0;
        }
        used += size;
    }
    rows.push(&text[start..]);
    rows
}

impl Logs {
    pub fn render(&mut self, frame: &mut Frame<'_>, area: Rect, t: &Theme) {
        if area.is_empty() {
            return;
        }
        let width = usize::from(area.width);
        let height = usize::from(area.height);
        let mut row = |y: usize, line: Line| {
            if y < height {
                frame.render_widget(
                    Paragraph::new(line),
                    Rect::new(area.x, area.y + y as u16, area.width, 1),
                );
            }
        };
        let b = &self.buffer;
        let filter = &b.filter;
        let source = filter
            .source
            .and_then(|i| self.names.get(i))
            .map_or("All sources", String::as_str);
        let state = if self.paused {
            "PAUSED"
        } else if b.filtering() {
            "FILTERING"
        } else if self.cursor.is_some() {
            "BROWSE"
        } else {
            "FOLLOW"
        };
        let color = if self.paused { t.warning } else { t.success };
        row(
            0,
            Line::from(vec![
                state.fg(color).bold(),
                format!("  {} / {}   ", b.visible.len(), b.len()).fg(t.muted),
                self.name.as_str().fg(t.text).bold(),
                format!("   {source}   {}   ", LEVELS[filter.level]).fg(t.accent),
                filter.query.as_str().fg(t.info),
            ]),
        );
        let hints = height >= 6;
        let top = 1;
        let bottom = height.saturating_sub(usize::from(hints) + usize::from(height >= 3));
        self.page = bottom.saturating_sub(top);
        if hints {
            let help = if self.editing() {
                "Enter apply    Esc cancel    Ctrl+U clear"
            } else if width < 65 {
                "/ find   c source   l level   Space pause   f follow"
            } else {
                "/ find   r regex   c source   l level   x clear   e/E errors   v select   y copy   o export   A ask"
            };
            row(height - 1, Line::from(help).fg(t.secondary));
        }
        if height >= 3 {
            let info = if !self.notice.is_empty() {
                Line::from(self.notice.as_str()).fg(t.warning)
            } else if let Some((query, regex)) = &self.search {
                let label = if *regex { "Regex" } else { "Search" };
                Line::from(format!("{label}  {query}_")).fg(t.accent)
            } else if self.wrap && (self.more || self.line_offset > 0) {
                Line::from("Long record    n next page    p previous page    w disable wrapping")
                    .fg(t.accent)
            } else {
                Line::from(vec![
                    self.status.as_str().fg(t.secondary),
                    "   Space pause   f follow   w wrap   t time   j JSON   u reconnect"
                        .fg(t.muted),
                ])
            };
            row(bottom, info);
        }
        if self.page == 0 {
            return;
        }
        let Some(selected) = b.index(self.cursor) else {
            if b.len() > 0 {
                row(
                    top,
                    Line::from(if b.filtering() {
                        "Filtering logs"
                    } else {
                        "No matches. Press x to reset filters."
                    })
                    .fg(t.muted),
                );
            } else if height < 3 {
                row(top, Line::from(self.status.as_str()).fg(t.muted))
            }
            return;
        };
        let range = self.range();
        let show_time = self.timestamps && width >= 52;
        let show_source = width >= 24;
        let show_level = width >= 36;
        let mut lines = std::collections::VecDeque::new();
        self.more = false;
        // Keep the selected record visible even when earlier records wrap.
        // Generate only enough screen rows to fill the viewport.
        let mut add = |idx: usize, above: bool, remaining: usize| {
            let Some(entry) = b.row(b.visible[idx]) else {
                return 0;
            };
            let focused = idx == selected;
            let marked = self.anchor.is_some() && range.as_ref().is_some_and(|r| r.contains(&idx));
            let (marker, bg) = if focused {
                ("> ", t.elevated)
            } else if marked {
                ("| ", t.surface)
            } else {
                ("  ", t.bg)
            };
            let mut prefix = vec![marker.fg(t.accent)];
            if show_time {
                let time = entry
                    .line
                    .timestamp
                    .as_deref()
                    .and_then(|s| s.get(11..19))
                    .unwrap_or("--:--:--");
                prefix.push(format!("{time}  ").fg(t.muted));
            }
            if show_source {
                let name = self.names.get(entry.source).map_or("app", String::as_str);
                prefix.push(format!("{name:<9} ").fg(if entry.source == 0 {
                    t.info
                } else {
                    t.accent
                }));
            }
            if show_level {
                let level = if entry.level > 0 {
                    LEVELS[entry.level]
                } else if entry.line.stderr {
                    "stderr"
                } else {
                    "stdout"
                };
                let color = match entry.level {
                    1 | 2 => t.muted,
                    3 => t.success,
                    4 => t.warning,
                    5 | 6 => t.error,
                    _ => t.secondary,
                };
                prefix.push(format!("{level:<6} ").fg(color));
            }
            let indent = prefix.iter().map(Span::width).sum();
            let message = if self.compact {
                entry.message.as_deref().unwrap_or(&entry.line.text)
            } else {
                &entry.line.text
            };
            let parts = if self.wrap && focused {
                let mut parts = split(
                    message,
                    width.saturating_sub(indent).max(1),
                    self.line_offset + remaining + 1,
                );
                self.line_offset = self.line_offset.min(parts.len().saturating_sub(1));
                self.more = parts.len() > self.line_offset + remaining;
                parts.truncate(self.line_offset + remaining);
                parts.drain(..self.line_offset);
                parts
            } else if self.wrap {
                split(message, width.saturating_sub(indent).max(1), remaining)
            } else {
                vec![message]
            };
            let count = parts.len();
            let block = parts
                .into_iter()
                .enumerate()
                .map(|(i, part)| {
                    let mut spans = if i == 0 {
                        std::mem::take(&mut prefix)
                    } else {
                        vec![Span::raw(" ".repeat(indent))]
                    };
                    spans.push(part.fg(t.text));
                    Line::from(spans).style(Style::new().bg(bg))
                })
                .collect::<Vec<_>>();
            if above {
                for line in block.into_iter().rev() {
                    lines.push_front(line)
                }
            } else {
                lines.extend(block)
            }
            count
        };
        let mut left = self.page;
        left -= add(selected, false, left);
        let mut next = selected + 1;
        while next < b.visible.len() && left > self.page / 2 {
            left -= add(next, false, left - self.page / 2);
            next += 1;
        }
        for i in (0..selected).rev() {
            if left == 0 {
                break;
            }
            left -= add(i, true, left);
        }
        while next < b.visible.len() && left > 0 {
            left -= add(next, false, left);
            next += 1;
        }
        for (i, line) in lines.into_iter().enumerate() {
            row(top + i, line)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use capsule_runtime::observe::LogLine;
    use crossterm::event::{KeyCode, KeyEvent};
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn search_jump_select_and_pause_are_independent() -> anyhow::Result<()> {
        let mut viewer = Logs::default();
        for text in ["ERROR early", "info socket", "fatal later", "debug done"] {
            viewer.buffer.push(
                0,
                LogLine {
                    timestamp: None,
                    stderr: false,
                    text: text.into(),
                },
            )
        }
        while viewer.tick() {}
        let press = |viewer: &mut Logs, c: char| viewer.key(KeyEvent::from(KeyCode::Char(c)));
        press(&mut viewer, 'e');
        assert!(viewer.selection().contains("later"));
        press(&mut viewer, 'v');
        press(&mut viewer, 'E');
        let lines = viewer.selection();
        assert!(lines.contains("early") && lines.contains("socket") && !lines.contains("done"));
        press(&mut viewer, ' ');
        assert!(viewer.paused);
        press(&mut viewer, '/');
        for c in "socket".chars() {
            press(&mut viewer, c)
        }
        viewer.key(KeyEvent::from(KeyCode::Enter));
        while viewer.tick() {}
        assert_eq!(viewer.buffer.visible.len(), 1);
        assert!(viewer.selection().contains("socket"));
        press(&mut viewer, 'x');
        press(&mut viewer, 'f');
        while viewer.tick() {}
        assert!(!viewer.paused && viewer.selection().contains("done"));
        let theme = crate::theme::load("capsule-dark", "truecolor", false, false)?;
        for (w, h) in [(0, 0), (1, 1), (24, 6), (90, 24)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h))?;
            terminal.draw(|f| viewer.render(f, f.area(), &theme))?;
        }
        Ok(())
    }

    #[test]
    fn wrapping_preserves_graphemes() {
        assert_eq!(split("界🙂e\u{301}", 2, 10), vec!["界", "🙂", "e\u{301}"]);
    }

    #[test]
    fn can_page_through_a_single_wrapped_record() -> anyhow::Result<()> {
        let theme = crate::theme::load("monochrome", "none", true, true)?;
        let mut viewer = Logs::default();
        viewer.buffer.push(
            0,
            LogLine {
                timestamp: None,
                stderr: false,
                text: "0123456789".repeat(12),
            },
        );
        while viewer.tick() {}
        let mut terminal = Terminal::new(TestBackend::new(24, 6))?;
        viewer.key(KeyEvent::from(KeyCode::Char('w')));
        terminal.draw(|f| viewer.render(f, f.area(), &theme))?;
        assert!(viewer.more);
        viewer.key(KeyEvent::from(KeyCode::Char('n')));
        terminal.draw(|f| viewer.render(f, f.area(), &theme))?;
        assert_eq!(viewer.line_offset, 3);
        viewer.key(KeyEvent::from(KeyCode::Char('p')));
        assert_eq!(viewer.line_offset, 0);
        Ok(())
    }
}
