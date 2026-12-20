use super::*;
use crate::{actions::COMMANDS, forms::visible, wizard::Page};

pub fn wizard(f: &mut Frame<'_>, a: &mut App, r: Rect) {
    let t = a.theme;
    if let Some((title, _, _)) = &a.busy {
        let area = box_area(f, r, title, t, true);
        let mut lines = a
            .stages
            .iter()
            .map(|s| Line::from(s.clone().fg(t.secondary)))
            .collect::<Vec<_>>();
        if let Some(s) = &a.activity {
            lines.push(Line::from(s.clone().fg(t.accent).bold()))
        }
        let offset = lines.len().saturating_sub(area.height as usize) as u16;
        f.render_widget(Paragraph::new(lines).scroll((offset, 0)), area);
        return;
    }
    let Some(w) = &a.wizard else { return };
    let (heading, keys) = w.hint();
    let area = box_area(f, r, heading, t, true);
    let [banner, center, buttons] = Layout::vertical([Length(3), Min(1), Length(2)]).areas(area);
    let label = if let Some(a) = &w.analysis {
        let p = &a.report.project;
        format!(
            "  {}   /   {}   {}    {} files",
            p.name,
            p.runtime(),
            p.framework.as_deref().unwrap_or("-"),
            a.files.len()
        )
    } else {
        "  Prepare an isolated snapshot and review it before launching.".into()
    };
    line(f, banner, 1, Line::from(clean(&label).fg(t.secondary)));
    let row = w.row;
    let page = w.page;
    let entries = w.rows();
    line(f, buttons, 1, Line::from(keys.fg(t.accent).bold()));
    if page == Page::Review
        && let Some(n) = keys.find("Y  Confirm launch")
    {
        a.hits
            .footer
            .push((Rect::new(buttons.x + n as u16, buttons.y + 1, 17, 1), 'y'))
    }
    if page == Page::Environment && entries.is_empty() {
        line(
            f,
            center,
            0,
            Line::from("No variables detected. Continue with Tab.".fg(t.secondary)),
        )
    }
    if page == Page::Source {
        line(
            f,
            center,
            center.height.saturating_sub(2),
            Line::from(
                "  Examples   ./my-project    github.com/user/project    owner/repo".fg(t.muted),
            ),
        )
    }
    if matches!(page, Page::Review | Page::Failed) {
        let bg = if page == Page::Failed {
            t.error
        } else {
            t.text
        };
        let body = entries
            .into_iter()
            .skip(row)
            .map(|v| Line::from(clean(&v).fg(bg)))
            .collect::<Vec<_>>();
        f.render_widget(Paragraph::new(body).wrap(Wrap { trim: false }), center);
    } else {
        tables::scrolling(
            f,
            a,
            center,
            entries.into_iter().map(|v| (v, t.text)).collect(),
            row,
        )
    }
}
fn popup(f: &mut Frame<'_>, title: &str, rows: u16, width: u16, t: Theme) -> Rect {
    let screen = f.area();
    let w = width.min(screen.width - 4);
    let h = rows.min(screen.height - 2);
    let area = Rect::new(
        screen.x + (screen.width - w) / 2,
        screen.y + (screen.height - h) / 2,
        w,
        h,
    );
    f.render_widget(Clear, area);
    box_area(f, area, title, t, true)
}
fn input(f: &mut Frame<'_>, title: &str, v: &str, hidden: bool, t: Theme) {
    let r = popup(f, title, 7, 82, t);
    let val = visible(v, r.width.saturating_sub(5), hidden);
    line(
        f,
        r,
        1,
        Line::from(vec![" > ".fg(t.accent), val.fg(t.text), "_".fg(t.accent)]),
    );
    line(
        f,
        r,
        3,
        Line::from(" Enter  Accept     Ctrl+U  Clear     Esc  Cancel".fg(t.secondary)),
    )
}
fn choice(
    f: &mut Frame<'_>,
    hits: &mut Hits,
    r: Rect,
    index: usize,
    label: Line<'static>,
    style: Style,
) {
    hits.palette.push((r, index));
    f.render_widget(Paragraph::new(label).style(style), r)
}

fn controls(f: &mut Frame<'_>, hits: &mut Hits, area: Rect, action: &str, t: Theme) {
    let y = area.bottom() - 1;
    let x = area.x + 1;
    let label = format!(" Enter  {action} ");
    let yes = Rect::new(x, y, label.width() as u16, 1);
    let no = Rect::new(yes.right() + 2, y, 13, 1);
    let highlight = if t.accent == Color::Reset {
        Style::new().reversed()
    } else {
        Style::new().fg(t.accent).bg(t.selection)
    };
    f.render_widget(Paragraph::new(label).style(highlight.bold()), yes);
    f.render_widget(Paragraph::new(" Esc  Cancel ").fg(t.secondary), no);
    hits.footer.extend([(yes, '\n'), (no, '\x1b')]);
}

fn icons(f: &mut Frame<'_>, hits: &mut Hits, t: Theme, n: usize) {
    use crate::icons::Mode;
    let r = popup(f, "Icon preview", 18, 82, t);
    let [list, samples] = Layout::horizontal([Length(18), Min(1)]).areas(r);
    let mode = Mode::ALL[n];
    let actual = mode.resolved(t.ascii);
    line(f, list, 0, Line::from("  Mode".fg(t.muted)));
    line(f, samples, 0, Line::from("  Preview".fg(t.muted)));
    for (i, option) in Mode::ALL.iter().enumerate() {
        let row = Rect::new(list.x, list.y + 2 + i as u16, list.width - 1, 1);
        choice(
            f,
            hits,
            row,
            i,
            Line::from(format!("  {}", option.name())),
            selected(t, i == n),
        )
    }
    let columns = Layout::horizontal([Fill(1); 3]).split(samples);
    for (i, icon) in [
        Icon::Capsule,
        Icon::GitHub,
        Icon::Branch,
        Icon::Folder,
        Icon::File,
        Icon::Terminal,
        Icon::Docker,
        Icon::Container,
        Icon::Postgres,
        Icon::Redis,
        Icon::Node,
        Icon::Python,
        Icon::Rust,
        Icon::React,
        Icon::Next,
        Icon::Go,
        Icon::Ai,
        Icon::Model,
        Icon::Settings,
        Icon::Secret,
        Icon::Logs,
        Icon::Success,
        Icon::Warning,
        Icon::Error,
    ]
    .into_iter()
    .enumerate()
    {
        line(
            f,
            columns[i / 8],
            2 + (i % 8) as u16,
            Line::from(vec![
                format!("  {}", actual.slot(icon)).fg(t.accent),
                icon.label().fg(t.text),
            ]),
        )
    }
    let note = if t.ascii && matches!(mode, Mode::Nerd | Mode::Unicode | Mode::Auto) {
        "ASCII mode overrides these glyphs. Disable it in Settings to switch."
    } else {
        match mode {
            Mode::Nerd => "Use a Nerd Font. If symbols are missing, try unicode.",
            Mode::Auto => "Standard Unicode with a fallback for ASCII terminals.",
            Mode::Unicode => "Standard Unicode. No patched font required.",
            Mode::Ascii => "Single-width ASCII symbols for basic terminals.",
            Mode::None => "Text labels only. No icons.",
        }
    };
    line(
        f,
        r,
        r.height - 4,
        Line::from(format!("  {note}").fg(t.secondary)),
    );
    controls(f, hits, r, "Save", t)
}

fn providers(f: &mut Frame<'_>, a: &mut App, n: usize) {
    use capsule_ai::Kind;
    let t = a.theme;
    let list = a.chat.home_provider_list();
    let r = popup(f, "Switch AI provider", list.len() as u16 + 9, 76, t);
    let cfg = a.chat.home_config();
    let notice = if cfg.local_only || a.options.offline {
        "Local providers only"
    } else {
        "Current session"
    };
    line(
        f,
        r,
        0,
        Line::from(vec![
            format!("  {}{notice}", t.icons.slot(Icon::Provider)).fg(t.secondary),
            "    /ai setup for credentials".fg(t.muted),
        ]),
    );
    for (i, provider) in list.into_iter().enumerate() {
        let row = Rect::new(r.x, r.y + 2 + i as u16, r.width, 1);
        let kind = match provider {
            Kind::Ollama | Kind::Lmstudio => "Local server",
            Kind::Compatible => "Custom endpoint",
            _ if provider.cli() => "CLI login",
            _ => "API key",
        };
        let mut label = Line::from(vec![
            format!("  {:24}", provider.title()).into(),
            format!("{kind:22}").fg(t.secondary),
        ]);
        if provider == cfg.provider {
            label.push_span("Selected".fg(t.secondary_accent))
        }
        choice(f, &mut a.hits, row, i, label, selected(t, i == n))
    }
    line(
        f,
        r,
        r.height - 3,
        Line::from("  Switching providers does not send project data.".fg(t.secondary)),
    );
    controls(f, &mut a.hits, r, "Select", t)
}
pub fn modal(f: &mut Frame<'_>, a: &mut App) {
    let t = a.theme;
    a.hits.footer.clear();
    a.hits.palette.clear();
    a.hits.rows.clear();
    a.hits.nav.clear();
    if let Some((value, _)) = &a.reveal {
        let r = popup(f, "Sensitive value   /   Any key to mask", 9, 98, t);
        f.render_widget(
            Paragraph::new(value.as_str())
                .fg(t.warning)
                .wrap(Wrap { trim: false }),
            r,
        );
        return;
    }
    let Some(dialog) = &a.modal else { return };
    match dialog {
        Dialog::Icons(n) => icons(f, &mut a.hits, t, *n),
        Dialog::Providers(n) => providers(f, a, *n),
        Dialog::Input(kind, s) => input(f, &kind.title(), s, kind.secret(), t),
        Dialog::Purge(i, s) => input(
            f,
            &format!("Type {} to permanently delete the listed data", i.name),
            s,
            false,
            t,
        ),
        Dialog::View(title, lines, n) => {
            let r = popup(
                f,
                &format!("{title}   /   Esc  Close"),
                (lines.len() + 6).min(55) as u16,
                112,
                t,
            );
            let v = lines
                .iter()
                .skip(*n)
                .map(|s| Line::from(clean(s).fg(t.text)))
                .collect::<Vec<_>>();
            f.render_widget(Paragraph::new(v).wrap(Wrap { trim: false }), r)
        }
        Dialog::Confirm(msg, _) => {
            let r = popup(
                f,
                "Confirm action",
                (msg.lines().count() + 10).min(45) as u16,
                94,
                t,
            );
            let [body, buttons] = Layout::vertical([Min(1), Length(2)]).areas(r);
            let v = msg
                .lines()
                .skip(a.app_scroll)
                .map(|s| Line::from(clean(s).fg(t.text)))
                .collect::<Vec<_>>();
            f.render_widget(Paragraph::new(v).wrap(Wrap { trim: false }), body);
            let y = buttons.y + 1;
            let yes = Rect::new(buttons.x, y, 17, 1);
            let no = Rect::new(buttons.x + 18, y, 17, 1);
            line(f, yes, 0, Line::from(" [Y] Confirm ".fg(t.warning).bold()));
            line(f, no, 0, Line::from(" [N] Cancel ".fg(t.secondary)));
            a.hits.footer.push((yes, 'y'));
            a.hits.footer.push((no, 'n'));
        }
        Dialog::Palette(q, n) => {
            let mut style = t;
            if let Some(start) = a.palette_opened {
                style.accent = match start.elapsed().as_millis() {
                    0..=40 => t.muted,
                    41..=85 => t.secondary,
                    _ => t.accent,
                };
            }
            let r = popup(f, "Command palette", 19, 76, style);
            line(
                f,
                r,
                0,
                Line::from(
                    format!(
                        " {}{}_",
                        t.icons.slot(Icon::Search),
                        visible(q, r.width - 5, false)
                    )
                    .fg(t.accent)
                    .bold(),
                ),
            );
            let start = n.saturating_sub((r.height - 5) as usize);
            let matches = a.palette(q);
            if matches.is_empty() {
                line(
                    f,
                    r,
                    3,
                    Line::from("  No matching commands".fg(t.secondary)),
                );
            }
            for (pos, id) in matches
                .into_iter()
                .enumerate()
                .skip(start)
                .take(r.height as usize - 4)
            {
                let (title, key) = COMMANDS[id];
                let hint = a.disabled(id).unwrap_or(key);
                let row = Rect::new(r.x, r.y + 2 + (pos - start) as u16, r.width, 1);
                a.hits.palette.push((row, pos));
                f.render_widget(
                    Paragraph::new(format!(
                        " {} {title:35}  {hint}",
                        if pos == *n { ">" } else { " " }
                    ))
                    .style(if pos != *n && a.disabled(id).is_some() {
                        Style::new().fg(t.muted)
                    } else {
                        selected(t, pos == *n)
                    }),
                    row,
                )
            }
            controls(f, &mut a.hits, r, "Select", t);
        }
        Dialog::Themes(n, _) => {
            let r = popup(f, "Appearance   /   Live preview", 18, 76, t);
            let [list, swatches] = Layout::horizontal([Fill(1); 2]).areas(r);
            let start = n.saturating_sub((r.height - 4) as usize);
            for (i, name) in a
                .themes
                .iter()
                .enumerate()
                .skip(start)
                .take(r.height as usize - 3)
            {
                let row = Rect::new(list.x, list.y + 1 + (i - start) as u16, list.width, 1);
                a.hits.palette.push((row, i));
                f.render_widget(
                    Paragraph::new(format!(" {} {name}", if i == *n { ">" } else { " " }))
                        .style(selected(t, i == *n)),
                    row,
                )
            }
            for (i, (s, c)) in [
                ("Capsule", t.accent),
                ("Secondary accent", t.secondary_accent),
                ("Primary text", t.text),
                ("Secondary text", t.secondary),
                ("Ready", t.success),
                ("Review required", t.warning),
                ("Failed", t.error),
                ("Information", t.info),
            ]
            .into_iter()
            .enumerate()
            {
                line(
                    f,
                    swatches,
                    i as u16 + 1,
                    Line::from(vec![
                        format!("  {}   ", if t.ascii { "##" } else { "██" }).fg(c),
                        s.fg(c),
                    ]),
                )
            }
            controls(f, &mut a.hits, r, "Save", t);
        }
    }
}
