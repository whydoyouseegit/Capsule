mod dashboard;
mod dialogs;
mod tables;
use crate::{
    app::{App, Hits, SCREENS, Screen},
    forms::{Dialog, bytes, clean, pct, span},
    icons::Icon,
    theme::Theme,
};
use capsule_core::store::Status;
use ratatui::{
    Frame,
    layout::{Constraint::*, Layout, Margin, Rect},
    style::{Color, Modifier, Style, Stylize},
    symbols::border,
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph, Sparkline, Wrap},
};
pub(crate) use tables::details;
use unicode_width::UnicodeWidthStr;

fn line(f: &mut Frame<'_>, area: Rect, y: u16, text: impl Into<Line<'static>>) {
    if y < area.height {
        f.render_widget(
            Paragraph::new(text.into()),
            Rect::new(area.x, area.y + y, area.width, 1),
        )
    }
}
fn box_area(f: &mut Frame<'_>, r: Rect, title: &str, t: Theme, active: bool) -> Rect {
    let hue = if active { t.accent } else { t.border };
    let b = Block::bordered()
        .border_set(if t.ascii {
            border::Set {
                top_left: "+",
                top_right: "+",
                bottom_left: "+",
                bottom_right: "+",
                vertical_left: "|",
                vertical_right: "|",
                horizontal_top: "-",
                horizontal_bottom: "-",
            }
        } else {
            border::ROUNDED
        })
        .border_style(Style::new().fg(hue))
        .title(
            format!(" {title} ")
                .fg(if active { t.accent } else { t.secondary })
                .bold(),
        )
        .bg(t.surface);
    let inner = b.inner(r);
    f.render_widget(b, r);
    inner.inner(Margin::new(1, 0))
}
fn selected(t: Theme, on: bool) -> Style {
    if !on {
        return Style::new().fg(t.text);
    }
    let mut s = Style::new().bg(t.selection).fg(t.accent).bold();
    if t.accent == Color::Reset {
        s = s.add_modifier(Modifier::REVERSED)
    }
    s
}
fn status(t: Theme, s: Status) -> Color {
    match s {
        Status::Running => t.success,
        Status::Failed => t.error,
        Status::Starting | Status::Building | Status::Removing => t.warning,
        _ => t.secondary,
    }
}
fn screen_icon(s: Screen) -> Icon {
    match s {
        Screen::Dashboard => Icon::Dashboard,
        Screen::Applications => Icon::Projects,
        Screen::Services => Icon::Service,
        Screen::Resources => Icon::Monitor,
        Screen::Logs => Icon::Logs,
        Screen::Environment => Icon::Environment,
        Screen::Intelligence => Icon::Ai,
        Screen::Patches => Icon::Patch,
        Screen::Settings => Icon::Settings,
        Screen::Home => Icon::Home,
    }
}

fn header(f: &mut Frame<'_>, a: &App, r: Rect) {
    let t = a.theme;
    let title = if a.wizard.is_some() {
        "New application"
    } else {
        a.screen.title()
    };
    let mut left = Line::from(vec![
        format!("  {}Capsule ", t.icons.slot(Icon::Capsule))
            .bold()
            .fg(t.accent),
        env!("CARGO_PKG_VERSION").fg(t.muted),
        "  /  ".fg(t.muted),
        title.fg(t.text).bold(),
    ]);
    let mut right = Line::default();
    if a.busy.is_some() || a.chat.busy() || a.patches.busy() {
        let glyph = if !a.animation() || t.icons == crate::icons::Mode::None {
            t.icons.glyph(Icon::Loading)
        } else if t.ascii || t.icons == crate::icons::Mode::Ascii {
            ["-", "/", "|", "\\"][a.cycle as usize % 4]
        } else {
            ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"][a.cycle as usize % 8]
        };
        right.push_span(format!("{glyph} Busy   ").fg(t.warning))
    }
    let alive = a.data.engine.is_some();
    // Dashboard already has a single diagnostic action for an offline engine.
    if alive || a.wizard.is_some() || a.screen != Screen::Dashboard {
        let (label, color) = if alive {
            ("Docker ready", t.success)
        } else if !a.checked {
            ("Checking Docker", t.secondary)
        } else if r.width >= 100 {
            ("Docker Engine unavailable", t.warning)
        } else {
            ("Docker offline", t.warning)
        };
        right.push_span(format!("{}{label}   ", t.icons.slot(Icon::Docker)).fg(color));
    }
    let ai = if a.ai.enabled {
        a.ai.provider.title()
    } else {
        "AI off"
    };
    let room = usize::from(r.width).saturating_sub(left.width() + right.width() + 3);
    if room >= 5 {
        let label = console::truncate_str(ai, room, "~");
        right.push_span(format!("{label}  ").fg(t.secondary));
        if a.ai.enabled && a.screen == Screen::Dashboard && r.width >= 120 {
            right.push_span(format!("{}  ", clean(&a.usage)).fg(t.muted));
        }
    }
    left.push_span(" ".repeat((r.width as usize).saturating_sub(left.width() + right.width())));
    left.spans.extend(right.spans);
    line(f, r, 0, left);
    if r.height > 1 {
        let rule = if t.ascii { "-" } else { "─" };
        line(
            f,
            r,
            1,
            Line::from(rule.repeat(r.width as usize).fg(t.border)),
        )
    }
}

fn nav(f: &mut Frame<'_>, a: &mut App, r: Rect) {
    let t = a.theme;
    let size = Rect::new(r.x + (r.width - 46) / 2, r.y + (r.height - 15) / 2, 46, 15);
    f.render_widget(Clear, size);
    let menu = box_area(f, size, "Switch screen", t, true);
    // Drop underlying targets while this floating menu owns focus.
    a.hits.rows.clear();
    a.hits.body = menu;
    for (n, screen) in SCREENS.into_iter().enumerate() {
        let row = Rect::new(menu.x, menu.y + 1 + n as u16, menu.width, 1);
        let id = (n + 1) % 10;
        let item = Line::from(vec![
            format!("  {id}   ").fg(t.secondary),
            t.icons.slot(screen_icon(screen)).fg(t.muted),
            Span::raw(screen.title()),
        ]);
        f.render_widget(Paragraph::new(item).style(selected(t, n == a.nav)), row);
        a.hits.nav.push((row, screen))
    }
    line(
        f,
        menu,
        12,
        Line::from("  Enter  Open      Esc  Back".fg(t.secondary)),
    );
    a.hits.footer.extend([
        (Rect::new(menu.x + 2, menu.y + 12, 11, 1), '\n'),
        (Rect::new(menu.x + 19, menu.y + 12, 9, 1), '\x1b'),
    ]);
}
fn shortcuts(f: &mut Frame<'_>, a: &mut App, r: Rect) {
    let t = a.theme;
    f.render_widget(Block::new().bg(t.surface), r);
    let mut commands = if a.wizard.is_some() {
        vec![
            ('\n', "Enter Select"),
            ('\t', "Tab Next"),
            ('\x1b', "Esc Back"),
        ]
    } else if a.sidebar {
        vec![('\n', "Enter Open"), ('\x1b', "Esc Back")]
    } else {
        match a.screen {
            Screen::Applications | Screen::Dashboard if a.data.instances.is_empty() => {
                let mut keys = vec![('n', "N New project")];
                if a.screen != Screen::Dashboard || a.data.engine.is_some() {
                    keys.push(('d', "D Diagnose"))
                }
                keys
            }
            Screen::Applications => vec![
                ('n', "N New"),
                ('s', "S Toggle"),
                ('r', "R Restart"),
                ('l', "L Logs"),
                ('x', "X Tests"),
                ('i', "I Inspect"),
                ('/', "/ Find"),
            ],
            Screen::Services | Screen::Environment if a.selected().is_none() => {
                vec![('2', "2 Applications")]
            }
            Screen::Services if a.service.is_none() => vec![('n', "N Add"), ('/', "/ Find")],
            Screen::Services => vec![
                ('n', "N Add"),
                ('s', "S Toggle"),
                ('r', "R Restart"),
                ('c', "C Connect"),
                ('t', "T Shell"),
                ('l', "L Logs"),
            ],
            Screen::Environment => vec![
                ('n', "N Add"),
                ('\n', "Enter Edit"),
                ('g', "G Generate"),
                ('i', "I Import"),
                ('u', "U Undo"),
                ('v', "V Check"),
                ('w', "W Apply"),
            ],
            Screen::Dashboard if a.data.engine.is_none() => vec![
                ('n', "N New project"),
                ('\n', "Enter Details"),
                ('i', "I Inspect"),
                ('a', "A Ask AI"),
            ],
            Screen::Dashboard => vec![
                ('n', "N New project"),
                ('o', "O Open"),
                ('l', "L Logs"),
                ('a', "A Ask AI"),
                ('d', "D Diagnose"),
            ],
            Screen::Settings => vec![('\n', "Enter Change"), ('d', "D Diagnostics")],
            Screen::Logs => vec![('A', "Shift+A Analyze"), ('/', "/ Search")],
            _ => vec![('\t', "Tab Panels")],
        }
    };
    if a.wizard.is_none() && !a.sidebar {
        commands.insert(0, ('0', "0 Home"));
        commands.extend([('?', "? Help"), ('q', "Q Quit")]);
    }
    let mut x = r.x + 1;
    for (c, label) in commands {
        let width = label.width() as u16 + 2;
        if width > r.right().saturating_sub(x) {
            break;
        }
        let hit = Rect::new(x, r.y, width, 1);
        a.hits.footer.push((hit, c));
        let (k, name) = label.split_once(' ').unwrap_or((label, ""));
        line(
            f,
            hit,
            0,
            Line::from(vec![
                k.fg(t.accent).bold(),
                format!(" {name}").fg(t.secondary),
            ]),
        );
        x += width;
    }
    if let Some(name) = &a.name
        && name.width() + 4 < usize::from(r.right().saturating_sub(x))
    {
        let area = Rect::new(x, r.y, r.right() - x - 1, 1);
        line(
            f,
            area,
            0,
            Line::from(clean(name).fg(t.text)).right_aligned(),
        )
    }
}
pub fn render(f: &mut Frame<'_>, a: &mut App) {
    let t = a.theme;
    let area = f.area();
    a.hits = Hits::default();
    f.render_widget(Block::default().bg(t.bg).fg(t.text), area);
    if area.width < 80 || area.height < 20 {
        f.render_widget(
            Paragraph::new("Capsule needs 80 x 20. Resize or press Ctrl+C.")
                .fg(t.warning)
                .wrap(Wrap { trim: true }),
            area,
        );
        return;
    }
    if a.screen == Screen::Home && a.wizard.is_none() && !a.sidebar {
        a.hits.body = area;
        crate::home::render::render(f, a, area);
        if a.modal.is_some() || a.reveal.is_some() {
            dialogs::modal(f, a)
        }
        return;
    }
    let [head, body, status_bar, footer] = Layout::vertical([
        Length(if a.prefs.compact { 1 } else { 2 }),
        Min(1),
        Length(1),
        Length(1),
    ])
    .areas(area);
    header(f, a, head);
    let body = body.inner(Margin::new(1, 0));
    a.hits.body = body;
    if a.wizard.is_some() {
        dialogs::wizard(f, a, body)
    } else {
        match a.screen {
            Screen::Home => {} // The screen picker is open.
            Screen::Dashboard => dashboard::render(f, a, body),
            Screen::Applications | Screen::Services | Screen::Environment | Screen::Settings => {
                tables::render(f, a, body)
            }
            Screen::Resources => a.resources.render(f, body, &t),
            Screen::Logs => a.logs.render(f, body, &t),
            Screen::Patches => a.patches.render(f, body, &t),
            Screen::Intelligence => a.chat.render(f, body, &t),
        }
    }
    let (text, color) = if let Some((name, time, _)) = &a.busy {
        (
            format!(
                "{}   {:.1}s    Ctrl+C  Cancel",
                a.activity.as_deref().unwrap_or(name),
                time.elapsed().as_secs_f64()
            ),
            t.warning,
        )
    } else if let Some(n) = a.ops.front().filter(|n| {
        (a.screen != Screen::Dashboard || a.wizard.is_some()) && n.at.elapsed().as_secs() < 8
    }) {
        (
            n.text.clone(),
            if n.error {
                t.error
            } else if a.animation() && n.at.elapsed().as_secs() >= 6 {
                t.muted
            } else {
                t.success
            },
        )
    } else if !a.filter.is_empty() {
        (format!("Filter   {}   Esc  Clear", a.filter), t.info)
    } else if a.sidebar {
        (
            "Navigation   Up / Down    Enter  Open    Esc  Return".into(),
            t.accent,
        )
    } else {
        (
            if a.wizard.is_some() {
                String::new()
            } else {
                let switch = if a.screen == Screen::Patches {
                    "     [ ]  Switch patch"
                } else if a.data.instances.len() > 1 && a.screen != Screen::Settings {
                    "     [ ]  Switch app"
                } else {
                    ""
                };
                format!("Ctrl+P  Commands     Tab  Screens{switch}")
            },
            t.muted,
        )
    };
    line(f, status_bar, 0, Line::from(format!("  {text}").fg(color)));
    if a.sidebar {
        a.hits.footer.clear();
    }
    shortcuts(f, a, footer);
    if a.sidebar {
        nav(f, a, body);
    }
    if a.modal.is_some() || a.reveal.is_some() {
        dialogs::modal(f, a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, forms::Input, icons::Mode, theme::Settings};
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::{Terminal, backend::TestBackend};

    fn app() -> anyhow::Result<App> {
        App::configured(
            Options {
                no_color: true,
                offline: true,
                ..Default::default()
            },
            Settings::default(),
            Default::default(),
            "No requests".into(),
            None,
        )
    }

    fn click(a: &mut App, r: Rect) -> anyhow::Result<()> {
        a.mouse_event(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: r.x,
            row: r.y,
            modifiers: KeyModifiers::NONE,
        })
    }

    #[test]
    fn icon_and_provider_previews_capture_mouse_without_changing_preferences() -> anyhow::Result<()>
    {
        let mut a = app()?;
        let saved = a.prefs.icon_mode();
        let mut term = Terminal::new(TestBackend::new(80, 20))?;
        a.icon_preview();
        term.draw(|f| render(f, &mut a))?;
        assert_eq!(a.hits.palette.len(), Mode::ALL.len());
        let row = a.hits.palette[1].0;
        click(&mut a, row)?;
        assert!(matches!(a.modal, Some(Dialog::Icons(1))));
        term.draw(|f| render(f, &mut a))?;
        let cancel = a.hits.footer[1].0;
        click(&mut a, cancel)?;
        assert!(a.modal.is_none());
        assert_eq!(a.prefs.icon_mode(), saved);

        a.modal = Some(Dialog::Providers(0));
        term.draw(|f| render(f, &mut a))?;
        assert_eq!(a.hits.palette.len(), 2);
        let row = a.hits.palette[1].0;
        click(&mut a, row)?;
        assert!(matches!(a.modal, Some(Dialog::Providers(1))));
        let text: String = term
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("Ollama") && text.contains("LM Studio"));
        assert!(!text.contains("OpenAI API"));
        Ok(())
    }

    #[test]
    fn ascii_chrome_preserves_unicode_in_text_fields() -> anyhow::Result<()> {
        let mut a = app()?;
        a.theme.ascii = true;
        a.theme.icons = Mode::Ascii;
        a.input(Input::Search, "проект → база · 東京".into());
        let mut term = Terminal::new(TestBackend::new(80, 24))?;
        term.draw(|f| render(f, &mut a))?;
        let text: String = term
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("проект → база · 東") && text.contains("京"));
        assert!(!text.contains('╭'));
        Ok(())
    }
}
