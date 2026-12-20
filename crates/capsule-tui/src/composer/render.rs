use super::{Choices, Composer, Menu, catalog::COMMANDS, editor::Editor};
use crate::{forms::clean, icons::Icon, theme::Theme};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const GUTTER: u16 = 5;
const MENU_LIMIT: usize = 8;
const PAD: u16 = GUTTER + 3;

fn fit(v: &str, w: usize) -> String {
    let s = clean(v);
    console::truncate_str(&s, w, "~").into_owned()
}

fn column(v: &str, w: usize) -> String {
    let s = fit(v, w);
    let n = w.saturating_sub(s.width());
    s + &" ".repeat(n)
}

fn row(r: Rect, offset: u16) -> Rect {
    Rect::new(r.x, r.y + offset, r.width, 1)
}
fn inset(r: Rect, border: u16) -> Rect {
    Rect::new(
        r.x + border,
        r.y,
        r.width.saturating_sub(2 * border),
        r.height,
    )
}
fn shaded(f: &mut Frame<'_>, r: Rect, bg: Color) {
    f.render_widget(Clear, r);
    f.render_widget(Block::default().bg(bg), r);
}

fn status(f: &mut Frame<'_>, r: Rect, t: &Theme, c: Choices<'_>, menu: bool) {
    let hints = if menu {
        if t.ascii {
            "Up/Down  Move   Tab  Complete   Esc  Close"
        } else {
            "↑↓ Move   Tab Complete   Esc Close"
        }
    } else {
        "/ commands   @ projects   ? shortcuts"
    };
    let cols = r.width as usize;
    let left = if cols > 62 { hints } else { "/   @   ?" };
    let mut right = Line::default();
    let mut available = cols.saturating_sub(left.width() + 4);
    let app = if c.selected.is_empty() || available < 3 {
        String::new()
    } else {
        format!("@{}", fit(c.selected, 24.min(available.saturating_sub(1))))
    };
    available = available.saturating_sub(app.width() + 3);
    if !c.model.is_empty() && c.ai && available >= 8 {
        let v = fit(c.model, available.min(28));
        available = available.saturating_sub(v.width() + 3);
        right.push_span(v.fg(t.secondary));
        if !c.context.is_empty() && c.context.width() <= available {
            right.push_span(format!("   {}", clean(c.context)).fg(t.muted));
        }
    }
    if !app.is_empty() {
        if !right.spans.is_empty() {
            right.push_span("   ")
        }
        right.push_span(app.fg(t.secondary_accent));
    }
    let mut l = Line::from(left.fg(t.muted));
    l.push_span(" ".repeat(cols.saturating_sub(l.width() + right.width())));
    l.spans.extend(right.spans);
    f.render_widget(Paragraph::new(l), r)
}

fn caret_line(e: &Editor, start: usize, end: usize, t: &Theme) -> Line<'static> {
    let before = &e.text[start..e.cursor];
    let after = &e.text[e.cursor..end];
    let glyph = after.graphemes(true).next().unwrap_or("");
    let mut line = Line::default();
    line.push_span(before.to_owned().fg(t.text));
    if glyph.is_empty() {
        line.push_span(if t.ascii { "_" } else { "▏" }.fg(t.accent).bold());
    } else {
        line.push_span(glyph.to_owned().fg(t.text).add_modifier(Modifier::REVERSED));
        line.push_span(after[glyph.len()..].to_owned().fg(t.text))
    }
    line
}

impl Composer {
    pub fn height(&self, width: u16) -> u16 {
        let lines = self
            .input
            .rows(width.saturating_sub(PAD) as usize)
            .ranges
            .len();
        lines.clamp(1, 6) as u16 + 3
    }

    /// The caller reserves the bottom strip. Menus overlay previous output.
    pub fn render(&mut self, f: &mut Frame<'_>, r: Rect, t: &Theme, c: Choices<'_>) {
        self.menu_hits.clear();
        self.field_hits.clear();
        self.hint_hits.clear();
        if r.width < 12 || r.height < 4 {
            return;
        }
        let height = r.height - 1;
        let body = Rect::new(r.x, r.y, r.width, height);
        self.width = r.width.saturating_sub(PAD) as usize;
        let rows = self.input.rows(self.width);
        let visible = (height - 2) as usize;
        let top = (rows.active + 1).saturating_sub(visible);
        shaded(f, body, t.input);
        for (i, range) in rows.ranges.iter().enumerate().skip(top).take(visible) {
            let at = row(body, (i - top + 1) as u16);
            let prompt = if t.ascii { ">" } else { "›" };
            if i == 0 || i == top {
                let arrow = if i > 0 {
                    if t.ascii { "^" } else { "↑" }
                } else {
                    prompt
                };
                f.render_widget(Paragraph::new(format!("  {arrow}").fg(t.accent).bold()), at);
            }
            let area = Rect::new(at.x + GUTTER, at.y, at.width - PAD + 1, 1);
            let line = if self.input.text.is_empty() {
                let hint = if c.ai && !c.selected.is_empty() {
                    "Ask about this project or type / for commands"
                } else {
                    "Type a command or mention a project"
                };
                Line::from(vec![
                    if t.ascii { "_" } else { "▏" }.fg(t.accent),
                    hint.fg(t.muted),
                ])
            } else if rows.active == i && self.search.is_none() {
                caret_line(&self.input, range.start, range.end, t)
            } else {
                Line::from(self.input.text[range.clone()].to_owned().fg(t.text))
            };
            f.render_widget(Paragraph::new(line), area);
            self.field_hits.push((area, range.clone()));
        }
        let menu = self.menu_open();
        let hints = inset(row(r, height), 2);
        status(f, hints, t, c, menu);
        if !menu && hints.width > 62 {
            if self.input.text.is_empty() {
                self.hint_hits
                    .push((Rect::new(hints.x, hints.y, 10, 1), '/'));
            }
            self.hint_hits
                .push((Rect::new(hints.x + 13, hints.y, 10, 1), '@'));
            self.hint_hits
                .push((Rect::new(hints.x + 26, hints.y, 11, 1), '?'));
        }
        if menu {
            self.popover(f, r, t, c)
        }
    }

    fn popover(&mut self, f: &mut Frame<'_>, r: Rect, t: &Theme, c: Choices<'_>) {
        let Some(q) = self.query() else { return };
        let indices = q.matches(c, &self.history);
        let menu = q.menu;
        let n = indices.len();
        let limit = MENU_LIMIT.min(r.y.saturating_sub(f.area().y + 2) as usize);
        if limit == 0 {
            return;
        }
        let visible = n.clamp(1, limit);
        let current = self.row.min(n.saturating_sub(1));
        let offset = (current + 1).saturating_sub(visible);
        let h = visible as u16 + 2;
        let area = Rect::new(r.x, r.y - h, r.width.min(108), h);
        shaded(f, area, t.surface);
        let title = inset(row(area, 0), 2);
        let (heading, empty) = match menu {
            Menu::Commands => ("Commands", "No matching commands"),
            Menu::Projects | Menu::Mentions => (
                "Projects",
                if c.apps.is_empty() {
                    "No saved applications. Use /run to start a project."
                } else {
                    "No matching application"
                },
            ),
            Menu::Themes => ("Themes", "No matching theme"),
            Menu::Models => (
                "Models",
                if c.ai {
                    "No matching models. Enter an explicit model ID."
                } else {
                    "Choose a provider with /ai setup"
                },
            ),
            Menu::History => ("History", "No matching commands in this session"),
        };
        let mut line = Line::from(heading.fg(t.secondary_accent).bold());
        if let Some(editor) = &self.search {
            let avail = title.width.saturating_sub(24) as usize;
            line.push_span(format!("   {} ", t.icons.glyph(Icon::Search)).fg(t.secondary));
            line.push_span(fit(&editor.text, avail).fg(t.text));
            line.push_span(if t.ascii { "_" } else { "▏" }.fg(t.accent))
        }
        let label = if n == 0 {
            String::from("0")
        } else if n > visible {
            format!("{}–{} of {n}", offset + 1, offset + visible)
        } else {
            format!("{n}")
        };
        line.push_span(
            " ".repeat((title.width as usize).saturating_sub(line.width() + label.width())),
        );
        line.push_span(label.fg(t.muted));
        f.render_widget(Paragraph::new(line), title);
        let mut footer = String::new();
        if n == 0 {
            f.render_widget(
                Paragraph::new(empty.fg(t.secondary)),
                inset(row(area, 1), 2),
            );
        }
        for (pos, &idx) in indices.iter().enumerate().skip(offset).take(visible) {
            let at = row(area, (pos - offset + 1) as u16);
            let focused = pos == current;
            let mut active = Style::default().fg(t.text).bg(t.surface);
            if focused {
                active = active.bg(t.selection);
                if t.accent == Color::Reset {
                    active = active.add_modifier(Modifier::REVERSED)
                }
            }
            let main = if focused { t.accent } else { t.text };
            let mut item = Line::default();
            let marker = if t.ascii { ">" } else { "›" };
            item.push_span(
                if focused {
                    format!(" {marker} ")
                } else {
                    "   ".into()
                }
                .fg(main),
            );
            match menu {
                Menu::Commands => {
                    let cmd = &COMMANDS[idx];
                    item.push_span(t.icons.slot(cmd.icon).fg(if focused {
                        t.accent
                    } else {
                        t.secondary
                    }));
                    item.push_span(format!(" /{:<13}", cmd.name).fg(main).bold());
                    let extra = cmd.availability(c).unwrap_or_default();
                    let width =
                        (at.width as usize).saturating_sub(item.width() + extra.width() + 3);
                    item.push_span(column(cmd.description, width).fg(if focused {
                        t.text
                    } else {
                        t.secondary
                    }));
                    item.push_span(extra.fg(t.warning));
                    if focused {
                        footer = format!("/{}  {}", cmd.name, cmd.args);
                        if !cmd.args.is_empty() {
                            footer.push_str(&format!("     Example   {}", cmd.example))
                        }
                    }
                }
                Menu::Projects | Menu::Mentions => {
                    let (name, framework, state, port) = &c.apps[idx];
                    item.push_span(t.icons.slot(Icon::stack(framework)).fg(main));
                    item.push_span(
                        format!(
                            " {}",
                            column(
                                &format!("@{name}"),
                                (at.width as usize).saturating_sub(46).min(42)
                            )
                        )
                        .fg(main)
                        .bold(),
                    );
                    item.push_span(column(framework, 20).fg(t.secondary));
                    let color = match state.to_ascii_lowercase().as_str() {
                        "running" => t.success,
                        "failed" => t.error,
                        _ => t.secondary,
                    };
                    item.push_span(column(state, 12).fg(color));
                    if *port != 0 {
                        item.push_span(format!(":{port}").fg(t.secondary))
                    }
                    if focused {
                        footer = if menu == Menu::Mentions {
                            "Mention another project to compare them".into()
                        } else {
                            "Tab  Insert project     Enter  Continue".into()
                        }
                    }
                }
                Menu::Models | Menu::Themes => {
                    let (value, icon, selected) = if menu == Menu::Themes {
                        (&c.themes[idx], Icon::Theme, false)
                    } else {
                        (&c.models[idx], Icon::Model, c.models[idx] == c.model)
                    };
                    item.push_span(t.icons.slot(icon).fg(t.secondary));
                    item.push_span(
                        format!(" {}", fit(value, at.width.saturating_sub(17) as usize)).fg(main),
                    );
                    if selected {
                        item.push_span("   Current".fg(t.secondary_accent))
                    }
                    footer = if menu == Menu::Themes {
                        "Move to preview    Enter  Save    Esc  Restore".into()
                    } else {
                        "Enter  Select model".into()
                    }
                }
                Menu::History => {
                    item.push_span(t.icons.slot(Icon::History).fg(t.secondary));
                    item.push_span(
                        format!(
                            " {}",
                            fit(
                                &self.history[idx].replace('\n', " "),
                                at.width.saturating_sub(8) as usize
                            )
                        )
                        .fg(main),
                    );
                    footer = "Enter  Restore for editing    Esc  Keep draft".into()
                }
            }
            f.render_widget(Paragraph::new(item).style(active), at);
            self.menu_hits.push((at, pos));
        }
        self.row = current;
        let footer = if footer.is_empty() {
            "Esc  Dismiss".into()
        } else {
            footer
        };
        f.render_widget(
            Paragraph::new(Span::raw(footer).fg(t.secondary)),
            inset(row(area, h - 1), 2),
        );
    }
}
