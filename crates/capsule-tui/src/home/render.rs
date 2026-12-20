use super::*;
use crate::icons::{self, Icon};
use capsule_core::store::Status;
use ratatui::{
    Frame,
    layout::{Constraint::*, Layout, Margin},
    style::{Color, Stylize},
    text::Line,
    widgets::{Paragraph, Wrap},
};
use unicode_width::UnicodeWidthStr;

fn line(f: &mut Frame<'_>, area: Rect, y: u16, content: Line<'_>) {
    if y < area.height {
        f.render_widget(
            Paragraph::new(content),
            Rect::new(area.x, area.y + y, area.width, 1),
        )
    }
}
fn fit(text: &str, w: usize) -> String {
    console::truncate_str(&clean(text), w, "…").into_owned()
}
fn header(f: &mut Frame<'_>, a: &App, r: Rect, compact: bool) {
    let t = a.theme;
    let mascot = !compact
        && a.prefs.mascot
        && !t.ascii
        && t.icons != Mode::Ascii
        && t.icons != Mode::None
        && t.accent != Color::Reset;
    let gap = if mascot { 15 } else { 1 };
    if mascot {
        icons::mascot(f, Rect::new(r.x, r.y, 12, 6), &t)
    }
    let text = Rect::new(r.x + gap, r.y, r.width.saturating_sub(gap), r.height);
    let brand = format!("{}Capsule", t.icons.slot(Icon::Capsule));
    let mut title = Line::from(vec![
        brand.fg(t.accent).bold(),
        format!("  v{}", env!("CARGO_PKG_VERSION")).fg(t.muted),
    ]);
    let cfg = a.chat.home_config();
    let alive = a.data.engine.is_some();
    let docker = if alive {
        "Docker ready"
    } else if a.checked {
        "Docker unavailable"
    } else {
        "Checking Docker"
    };
    let docker_color = if alive { t.success } else { t.warning };
    if compact {
        let ai = if cfg.enabled {
            cfg.provider.title()
        } else {
            "AI off"
        };
        let right = format!("{docker}    {ai}");
        let mut available = text.width as usize;
        available = available.saturating_sub(title.width() + right.width() + 7);
        title.push_span(format!("   {}", fit(&a.home.cwd, available)).fg(t.secondary));
        title.push_span(
            " ".repeat((text.width as usize).saturating_sub(title.width() + right.width() + 1)),
        );
        title.push_span(docker.fg(docker_color));
        title.push_span(format!("    {ai}").fg(t.secondary));
        line(f, text, 0, title);
        return;
    }
    line(f, text, 0, title);
    line(
        f,
        text,
        1,
        Line::from("From repository to running application. One command.".fg(t.text)),
    );
    line(
        f,
        text,
        3,
        Line::from(vec![
            t.icons.slot(Icon::Folder).fg(t.secondary_accent),
            fit(&a.home.cwd, text.width.saturating_sub(3) as usize).fg(t.secondary),
        ]),
    );
    let running = a
        .data
        .instances
        .iter()
        .filter(|i| a.status(i) == Status::Running)
        .count();
    let count = if alive || a.data.instances.is_empty() {
        format!("{running} running")
    } else {
        "Running unknown".into()
    };
    let model = if !cfg.enabled {
        "AI off".into()
    } else if cfg.model.is_empty() {
        cfg.provider.title().to_owned()
    } else {
        format!("{} / {}", cfg.provider.title(), cfg.model)
    };
    let room = (text.width as usize).saturating_sub(count.width() + docker.width() + 15);
    line(
        f,
        text,
        4,
        Line::from(vec![
            t.icons.slot(Icon::Docker).fg(docker_color),
            docker.fg(docker_color),
            "    ".into(),
            t.icons.slot(Icon::Ai).fg(t.muted),
            fit(&model, room).fg(t.secondary),
            format!("    {count}").fg(t.muted),
        ]),
    );
}
fn welcome(f: &mut Frame<'_>, a: &mut App, r: Rect) {
    let t = a.theme;
    let area = r.inner(Margin::new(1, 0));
    let mut apps = a.data.instances.iter().collect::<Vec<_>>();
    apps.sort_by_key(|i| std::cmp::Reverse(i.started_at.unwrap_or(i.created_at)));
    if apps.is_empty() {
        line(f, area, 0, Line::from("Get started".fg(t.text).bold()));
        for (i, (cmd, hint)) in [
            ("/inspect .", "Explore the current directory"),
            ("/run owner/repository", "Review a GitHub project"),
            ("/run ./my-app", "Launch a local application"),
        ]
        .iter()
        .enumerate()
        {
            let y = 2 + i as u16;
            line(
                f,
                area,
                y,
                Line::from(vec![
                    format!("  {cmd:26}").fg(t.secondary_accent),
                    hint.to_string().fg(t.secondary),
                ]),
            );
            if y < area.height {
                a.home.hits.push((
                    Rect::new(area.x, area.y + y, area.width, 1),
                    format!("fill:{cmd}"),
                ))
            }
        }
        if area.height >= 9 {
            line(
                f,
                area,
                7,
                Line::from(vec![
                    "Type ".fg(t.muted),
                    "/".fg(t.accent),
                    " to explore commands or ask a question below.".fg(t.muted),
                ]),
            );
        }
    } else {
        line(
            f,
            area,
            0,
            Line::from(vec![
                "Recent projects".fg(t.text).bold(),
                "    /projects".fg(t.muted),
            ]),
        );
        let namew = (area.width as usize / 3).clamp(16, 34);
        let techw = (area.width as usize / 4).clamp(12, 26);
        for (idx, i) in apps.into_iter().take(5).enumerate() {
            let y = 2 + idx as u16;
            if y >= area.height {
                break;
            }
            let status = a.status(i);
            let tech = i.framework.as_deref().unwrap_or(&i.runtime);
            let color = match status {
                Status::Running => t.success,
                Status::Failed => t.error,
                _ => t.secondary,
            };
            let icon = t.icons.slot(Icon::stack(tech));
            let name = fit(&i.name, namew - 2);
            let pad = " ".repeat(namew.saturating_sub(name.width()));
            let field = fit(tech, techw - 1);
            let space = " ".repeat(techw.saturating_sub(field.width()));
            let selected = a.name.as_deref() == Some(&i.name);
            let mut l = Line::from(vec![
                format!("  {icon}").fg(t.secondary_accent),
                format!("{name}{pad}").fg(if selected { t.accent } else { t.text }),
                format!("{field}{space}").fg(t.secondary),
                format!("{status:?}").fg(color),
            ]);
            l.push_span(format!("    :{}", i.deployment.external_port).fg(t.muted));
            line(f, area, y, l);
            a.home.hits.push((
                Rect::new(area.x, area.y + y, area.width, 1),
                format!("/chat {}", i.name),
            ))
        }
    }
}
fn spinner(a: &App) -> &'static str {
    if !a.animation() {
        return a.theme.icons.glyph(Icon::Loading);
    }
    if a.theme.ascii || a.theme.icons == Mode::Ascii {
        return ["-", "/", "|", "\\"][a.cycle as usize % 4];
    }
    if a.theme.icons == Mode::None {
        return "";
    }
    ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"][a.cycle as usize % 10]
}
fn transcript(f: &mut Frame<'_>, a: &mut App, r: Rect) {
    let t = a.theme;
    let mut lines = Vec::new();
    for item in &a.home.entries {
        let prefix = if item.error {
            Icon::Error
        } else {
            Icon::Capsule
        };
        let mark = t.icons.slot(prefix);
        let color = if item.error { t.error } else { t.accent };
        let mut title = Line::from(vec![
            mark.fg(color),
            item.title
                .clone()
                .fg(if item.error { t.error } else { t.text })
                .bold(),
        ]);
        if item.folded {
            title.push_span(format!("    +{} lines", item.body.len()).fg(t.muted))
        }
        lines.push(title);
        if !item.folded {
            for row in &item.body {
                let mut row = row.clone();
                row.spans.insert(0, "  ".into());
                lines.push(row)
            }
        }
        lines.push(Line::default());
    }
    let activity = a.chat.home_activity();
    if let Some((job, start, _)) = &a.busy {
        lines.push(Line::from(
            a.home
                .heading
                .as_deref()
                .unwrap_or(job)
                .to_owned()
                .bold()
                .fg(t.text),
        ));
        if !a.home.collapsed {
            lines.extend(
                a.stages
                    .iter()
                    .map(|s| Line::from(format!("  {}", clean(s)).fg(t.secondary))),
            )
        }
        let mut line = Line::default();
        if a.animation() && r.width >= 94 && !t.ascii {
            let at = a.cycle as usize % 18;
            let x = at.min(18 - at);
            line.push_span("─".repeat(x).fg(t.border));
            line.push_span("━━".fg(t.accent));
            line.push_span(format!("{}  ", "─".repeat(9 - x)).fg(t.border));
        }
        line.push_span(
            format!(
                "{}  {}    {:.1}s    Ctrl+C Cancel",
                spinner(a),
                a.activity.as_deref().unwrap_or(job),
                start.elapsed().as_secs_f64()
            )
            .fg(t.secondary_accent),
        );
        lines.push(line)
    } else if let Some(s) = activity {
        for (i, v) in s.lines().enumerate() {
            lines.push(Line::from(if i == 0 {
                format!("{}  {}", spinner(a), clean(v)).fg(t.secondary_accent)
            } else {
                clean(v).fg(t.text)
            }))
        }
    }
    let paragraph = Paragraph::new(lines)
        .fg(t.secondary)
        .wrap(Wrap { trim: false });
    let scrollbar = paragraph
        .line_count(r.width)
        .saturating_sub(r.height as usize);
    a.home.max_scroll = scrollbar;
    a.home.scroll = a.home.scroll.min(scrollbar);
    f.render_widget(
        paragraph.scroll(((scrollbar - a.home.scroll).min(u16::MAX as usize) as u16, 0)),
        r,
    )
}
fn buttons(f: &mut Frame<'_>, a: &mut App, area: Rect, items: &[(&str, String)]) {
    let mut x = area.x;
    for (i, (s, id)) in items.iter().enumerate() {
        let w = s.width() as u16;
        if x + w > area.right() {
            break;
        }
        let at = Rect::new(x, area.y, w, 1);
        line(
            f,
            at,
            0,
            Line::from(s.to_string().fg(if i == 0 {
                a.theme.accent
            } else {
                a.theme.secondary
            })),
        );
        a.home.hits.push((at, id.clone()));
        x += w + 4
    }
}
fn preview(f: &mut Frame<'_>, a: &mut App, r: Rect, rows: Vec<String>) {
    let t = a.theme;
    let [title, area, control] = Layout::vertical([Length(2), Min(1), Length(1)]).areas(r);
    line(
        f,
        title,
        0,
        Line::from("Review AI context".fg(t.accent).bold()),
    );
    let mut rows = rows.into_iter();
    let hint = rows.next().unwrap_or_default();
    let body = rows.map(|s| clean(&s)).collect::<Vec<_>>().join("\n");
    let paragraph = Paragraph::new(body)
        .fg(t.secondary)
        .wrap(Wrap { trim: false });
    let n = paragraph
        .line_count(area.width)
        .saturating_sub(area.height as usize);
    a.home.preview_scroll = a.home.preview_scroll.min(n);
    f.render_widget(paragraph.scroll((a.home.preview_scroll as u16, 0)), area);
    line(f, control, 0, Line::from(hint.fg(t.secondary_accent)))
}
pub(crate) fn render(f: &mut Frame<'_>, a: &mut App, area: Rect) {
    a.home.hits.clear();
    let t = a.theme;
    let margin = area.width.saturating_sub(132) / 2
        + if area.width < 95 || a.prefs.compact {
            1
        } else {
            3
        };
    let pane = area.inner(Margin::new(margin, if area.height > 24 { 1 } else { 0 }));
    if let Some(lines) = a
        .chat
        .home_update(pane.width.saturating_sub(5) as usize, &t)
    {
        a.home.push("Intelligence".into(), lines, false)
    }
    if !a.chat.busy() {
        a.home.showing_models = false
    }
    let preview_data = a.chat.home_preview();
    let welcome_screen =
        a.home.entries.is_empty() && a.busy.is_none() && !a.chat.busy() && preview_data.is_none();
    let h = a.home.composer.height(pane.width);
    let [head, body, composer] = Layout::vertical([
        Length(if welcome_screen { 7 } else { 2 }),
        Min(3),
        Length(h),
    ])
    .areas(pane);
    header(f, a, head, !welcome_screen);
    let r = body.inner(Margin::new(1, 0));
    if let Some(data) = preview_data {
        preview(f, a, r, data)
    } else if welcome_screen {
        welcome(f, a, r)
    } else {
        let [view, actions] = Layout::vertical([Min(1), Length(1)]).areas(r);
        transcript(f, a, view);
        if a.home.review {
            buttons(
                f,
                a,
                actions,
                &[
                    ("Y  Launch", "key:y".into()),
                    ("E  Configure", "key:e".into()),
                    ("N  Cancel", "key:n".into()),
                    ("↑↓  Scroll", "".into()),
                ],
            );
        } else if let Some((name, _)) = a.chat.home_patch() {
            let cmd = format!("/patches {name}");
            buttons(f, a, actions, &[("Review changes", cmd)]);
        } else if let Some(name) = a.home.launch_name.clone() {
            buttons(
                f,
                a,
                actions,
                &[
                    ("Open browser", format!("/open {name}")),
                    ("Logs", format!("/logs {name}")),
                    ("Manage", "/projects".into()),
                ],
            )
        } else if !a.home.entries.is_empty() {
            let fold = if a.home.entries.back().is_some_and(|e| e.folded) {
                "^O Expand"
            } else {
                "^O Collapse"
            };
            let mut items = vec![(fold, "key:o".into()), ("^Y Copy", "key:y".into())];
            if a.home.retry.is_some() {
                items.push(("^T Retry", "key:t".into()))
            }
            if a.home.max_scroll > 0 {
                items.push(("PgUp / PgDn   Scroll", "".into()))
            }
            buttons(f, a, actions, &items)
        }
    }
    let suggest = a.suggestions();
    a.home
        .composer
        .render(f, composer, &t, suggest.choices(&a.themes));
}
