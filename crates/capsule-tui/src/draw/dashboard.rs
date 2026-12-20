//! Overview with one status line, host telemetry and the active deployment.
use super::*;
use crate::icons::Icon;
use std::collections::VecDeque;

fn summary(f: &mut Frame<'_>, a: &mut App, r: Rect) {
    let t = a.theme;
    let services = a
        .data
        .instances
        .iter()
        .map(|i| i.deployment.services.len())
        .sum::<usize>();
    let mut row = Line::from(" ");
    if a.data.engine.is_some() {
        let count = |s| a.data.instances.iter().filter(|i| a.status(i) == s).count();
        let gap = if r.width < 94 { "   " } else { "      " };
        for (name, value, color) in [
            ("Running", count(Status::Running), t.success),
            ("Stopped", count(Status::Stopped), t.text),
            ("Services", services, t.text),
            ("Failed", count(Status::Failed), t.error),
            ("Unknown", count(Status::Unknown), t.warning),
        ] {
            if name == "Unknown" && value == 0 {
                continue;
            }
            row.push_span(
                value
                    .to_string()
                    .fg(if value > 0 { color } else { t.secondary })
                    .bold(),
            );
            row.push_span(format!(" {name}{gap}").fg(t.secondary));
        }
    } else {
        if a.checked {
            row.push_span(t.icons.slot(Icon::Warning).fg(t.warning));
            row.push_span("Docker Engine unavailable".fg(t.warning));
        } else {
            row.push_span("Checking Docker".fg(t.secondary));
        }
        if !a.data.instances.is_empty() {
            row.push_span(
                format!("   {} saved   {services} services", a.data.instances.len())
                    .fg(t.secondary),
            );
        }
        if a.checked {
            let text = " D  Diagnose ";
            let width = text.width() as u16;
            if row.width() + usize::from(width) < r.width as usize {
                let button = Rect::new(r.right() - width, r.y, width, 1);
                a.hits.footer.push((button, 'd'));
                f.render_widget(
                    Paragraph::new(text).fg(t.text).bg(t.selection).bold(),
                    button,
                );
            }
        }
    }
    line(f, r, 0, row)
}

fn trend(f: &mut Frame<'_>, area: Rect, history: &VecDeque<u64>, color: Color, ascii: bool) {
    let count = history.len().min(area.width as usize);
    if count < 2 || area.is_empty() {
        return;
    }
    let data: Vec<_> = history
        .iter()
        .skip(history.len() - count)
        .copied()
        .collect();
    let area = Rect::new(
        area.right() - count as u16,
        area.y,
        count as u16,
        area.height,
    );
    if ascii {
        let points = data
            .iter()
            .map(|n| b" .:-=+*#%@"[(*n as usize / 10).min(9)] as char)
            .collect::<String>();
        line(f, area, 0, Line::from(points.fg(color)));
    } else {
        f.render_widget(
            Sparkline::default()
                .style(Style::new().fg(color))
                .data(&data)
                .max(100),
            area,
        )
    }
}

fn host(f: &mut Frame<'_>, a: &App, r: Rect) {
    let t = a.theme;
    let h = a.data.host;
    let mut segments = Vec::new();
    if let Some(cpu) = h.cpu {
        segments.push((
            Icon::Cpu,
            "Host CPU",
            pct(Some(cpu)),
            Some(&a.cpu),
            t.success,
        ));
    }
    if let Some(memory) = h.memory {
        let mut text = bytes(Some(memory));
        if h.memory_total.is_some() && r.width >= 95 {
            text.push_str(&format!(" / {}", bytes(h.memory_total)));
        }
        segments.push((Icon::Memory, "Memory", text, Some(&a.ram), t.info));
    }
    let network = a.data.total.rx.zip(a.data.total.tx);
    if let Some((rx, tx)) = network.filter(|_| r.width >= 112) {
        segments.push((
            Icon::Network,
            "Network",
            format!(
                "{} in  {} out / s",
                bytes(Some(rx as u64)),
                bytes(Some(tx as u64))
            ),
            None,
            t.text,
        ));
    }
    if let Some(free) = h
        .disk_available
        .filter(|_| r.width >= 110 && (network.is_none() || r.width >= 164))
    {
        segments.push((Icon::Storage, "Disk free", bytes(Some(free)), None, t.text));
    }
    if segments.is_empty() {
        return;
    }
    f.render_widget(Block::default().bg(t.surface), r);
    let count = segments.len();
    let slots = Layout::horizontal(vec![Fill(1); count]).split(r);
    for (i, (icon, label, value, history, color)) in segments.into_iter().enumerate() {
        let cell = slots[i].inner(Margin::new(2, 0));
        let mut label = Line::from(vec![
            t.icons.slot(icon).fg(t.muted),
            format!("{label}  ").fg(t.secondary),
            value.fg(t.text).bold(),
        ]);
        if icon == Icon::Cpu && h.cores > 0 && label.width() + 20 < cell.width as usize {
            label.push_span(format!("   {} cores", h.cores).fg(t.muted))
        }
        let y = r.height / 2;
        if let Some(h) = history {
            let start = cell.x + (label.width() as u16 + 2).min(cell.width);
            trend(
                f,
                Rect::new(start, cell.y + y, cell.right() - start, 1),
                h,
                color,
                t.ascii,
            )
        }
        line(f, cell, y, label);
    }
}

fn heading(f: &mut Frame<'_>, area: Rect, t: Theme, label: &'static str, meta: String) {
    line(
        f,
        area,
        0,
        Line::from(vec![
            format!(" {label}  ").fg(t.text).bold(),
            meta.fg(t.muted),
        ]),
    )
}

fn activity(f: &mut Frame<'_>, a: &App, r: Rect) {
    if r.height < 2 {
        return;
    }
    let t = a.theme;
    let mut rows: Vec<Line> = Vec::new();
    let mut last = None;
    for op in &a.ops {
        if last == Some(&op.text) {
            continue;
        }
        last = Some(&op.text);
        rows.push(Line::from(vec![
            format!(" {:>3}s ago   ", op.at.elapsed().as_secs()).fg(t.muted),
            clean(&op.text).fg(if op.error { t.error } else { t.secondary }),
        ]));
        if rows.len() == 3 {
            break;
        }
    }
    for e in a.data.events.iter().rev().take(4) {
        rows.push(Line::from(vec![
            format!(" {} / {}   ", clean(&e.instance), clean(&e.source)).fg(t.secondary),
            clean(&e.action).fg(t.text),
        ]))
    }
    if rows.is_empty() {
        return;
    }
    heading(f, r, t, "Recent activity", String::new());
    let body = Rect::new(r.x, r.y + 1, r.width, r.height - 1);
    f.render_widget(Paragraph::new(rows), body)
}

fn saved(f: &mut Frame<'_>, a: &mut App, r: Rect) {
    if r.height < 2 {
        return;
    }
    let t = a.theme;
    let names = a.rows();
    let start = a.row.saturating_sub(r.height as usize - 2);
    for (n, item) in names
        .iter()
        .enumerate()
        .skip(start)
        .take(r.height as usize - 1)
    {
        let Some(i) = a.data.instances.iter().find(|i| i.name == item.0) else {
            continue;
        };
        let stack = i.framework.as_deref().unwrap_or(&i.runtime);
        let glyph = t.icons.slot(Icon::stack(stack));
        let width = (r.width as usize / 3).clamp(12, 40);
        let field = |s: &str, w: usize| {
            let text = clean(s);
            let short = console::truncate_str(&text, w, "~");
            format!("{short}{}", " ".repeat(w.saturating_sub(short.width())))
        };
        let row = Rect::new(r.x, r.y + 1 + (n - start) as u16, r.width, 1);
        a.hits.rows.push((row, n));
        let name = field(&i.name, width);
        let stack = field(stack, (r.width as usize / 4).clamp(8, 24));
        let parts = Line::from(vec![
            format!(" {glyph}{name}  ").bold(),
            format!("{stack}  ").fg(t.secondary),
            format!(":{:<5}   ", i.deployment.external_port).fg(t.secondary),
            "Unknown".fg(t.muted),
        ]);
        f.render_widget(
            Paragraph::new(parts).style(selected(t, n == a.row && !a.sidebar)),
            row,
        );
    }
}

fn selection(f: &mut Frame<'_>, a: &App, area: Rect) {
    let Some(i) = a.selected() else { return };
    let t = a.theme;
    let d = &i.deployment;
    let mut rows = vec![
        Line::from(clean(&i.name).fg(t.text).bold()),
        Line::from(d.url().fg(if a.status(i) == Status::Running {
            t.info
        } else {
            t.secondary
        })),
        Line::from(clean(&i.runtime).fg(t.secondary)),
        Line::from(
            format!(
                "{} CPU   {} limit",
                d.limits.cpu,
                bytes(Some(d.limits.memory))
            )
            .fg(t.secondary),
        ),
    ];
    if let Some(sha) = i.origin.commit.as_deref() {
        rows.push(Line::from(
            format!(
                "Revision   {}",
                clean(sha).chars().take(10).collect::<String>()
            )
            .fg(t.muted),
        ))
    }
    for s in &d.services {
        let p = s.spec.kind.provider();
        rows.push(Line::from(vec![
            t.icons.slot(Icon::stack(p.title)).fg(t.muted),
            format!("{} {}", p.title, clean(&s.spec.version)).fg(t.secondary),
        ]));
    }
    f.render_widget(Paragraph::new(rows), area)
}

pub fn render(f: &mut Frame<'_>, a: &mut App, area: Rect) {
    let t = a.theme;
    let h = a.data.host;
    let gap = u16::from(!a.prefs.compact);
    let graph = if h.cpu.is_some()
        || h.memory.is_some()
        || (area.width >= 110 && h.disk_available.is_some())
    {
        1 + 2 * gap
    } else {
        0
    };
    let [counts, _, resources, _, body] =
        Layout::vertical([Length(1), Length(gap), Length(graph), Length(gap), Min(1)]).areas(area);
    summary(f, a, counts);
    host(f, a, resources);

    let count = a.rows().len();
    let visible_events = (a.ops.len().min(3) + a.data.events.len().min(4)) as u16;
    let reserve = if visible_events == 0 {
        0
    } else {
        visible_events.min(4) + 1 + gap
    };
    let empty = a.data.instances.is_empty();
    let has_details = body.width >= 126 && count > 0 && !a.prefs.compact;
    let floor = if has_details {
        6
    } else if empty {
        3
    } else {
        4
    };
    let rows = u16::try_from(count)
        .unwrap_or(u16::MAX)
        .saturating_add(2)
        .max(floor)
        .min(body.height.saturating_sub(reserve).max(floor));
    let [apps, _, recent] = Layout::vertical([Length(rows), Length(gap), Min(0)]).areas(body);
    if empty {
        heading(f, apps, t, "Your workspace is empty", String::new());
        line(
            f,
            apps,
            1,
            Line::from(" Start with a local directory or a GitHub repository.".fg(t.secondary)),
        );
    } else {
        let [list, side] =
            Layout::horizontal([Min(1), Length(if has_details { 35 } else { 0 })]).areas(apps);
        let suffix = if a.running_only {
            "running"
        } else if a.data.engine.is_none() {
            "saved"
        } else {
            "total"
        };
        let filter = if a.filter.is_empty() {
            String::new()
        } else {
            format!("   / {}", clean(&a.filter))
        };
        heading(
            f,
            list,
            t,
            "Applications",
            format!("{count} {suffix}{filter}"),
        );
        let table = Rect::new(
            list.x,
            list.y + 1,
            list.width,
            list.height.saturating_sub(1),
        );
        if a.data.engine.is_some() || count == 0 {
            tables::applications(f, a, table)
        } else {
            saved(f, a, list)
        }
        if has_details {
            selection(f, a, side)
        }
    }
    activity(f, a, recent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, theme::Settings};
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn unavailable_engine_displays_one_diagnostic_and_no_placeholder_graphs() -> anyhow::Result<()>
    {
        let mut app = App::configured(
            Options {
                screen: Some("dashboard".into()),
                no_color: true,
                ..Default::default()
            },
            Settings::default(),
            Default::default(),
            "No requests".into(),
            None,
        )?;
        app.checked = true;
        for (w, h) in [(78, 16), (118, 30), (198, 55)] {
            let mut term = Terminal::new(TestBackend::new(w, h))?;
            app.hits = Hits::default();
            term.draw(|f| render(f, &mut app, f.area()))?;
            let buffer = term.backend().buffer();
            let text: String = buffer.content.iter().map(|c| c.symbol()).collect();
            assert!(text.contains("Your workspace is empty"));
            assert!(text.contains("Docker Engine unavailable"));
            assert!(text.contains("Diagnose"));
            assert!(!text.contains("Quick actions"));
            assert!(!text.contains("Host CPU"));
            assert!(!text.contains("Memory"));
            assert_eq!(app.hits.footer.len(), 1);
            assert_eq!(app.hits.footer[0].1, 'd');
        }
        Ok(())
    }
}
