use super::*;
use crate::monitor::Metrics;
use capsule_core::store::Instance;

pub fn details(i: &Instance, m: Option<&Metrics>) -> Vec<String> {
    let d = &i.deployment;
    let mut lines = vec![
        i.name.clone(),
        format!(
            "State   {:?}",
            m.map(|m| m.status).unwrap_or(Status::Unknown)
        ),
        format!("Saved   {:?}", i.status),
        format!(
            "Health  {}",
            m.and_then(|m| m.health.as_deref()).unwrap_or("Unknown")
        ),
        d.url(),
        String::new(),
        format!("Runtime   {}", i.runtime),
        format!("Stack     {}", i.framework.as_deref().unwrap_or("-")),
        format!("Config    {}", i.config.as_deref().unwrap_or("Detected")),
        format!("Port      {} -> {}", d.external_port, d.internal_port),
        format!("Memory    {}", bytes(Some(d.limits.memory))),
        format!("CPU       {}", d.limits.cpu),
        format!("PIDs      {}", d.limits.pids),
        format!("Uptime    {}", span(m.and_then(|m| m.uptime))),
        format!("Created   {}", i.created_at),
        format!(
            "Started   {}",
            i.started_at
                .map(|v| v.to_string())
                .unwrap_or_else(|| "-".into())
        ),
        "Source".into(),
        i.origin.source.clone(),
        format!("Path   {}", i.origin.path),
        format!("SHA    {}", i.origin.commit.as_deref().unwrap_or("-")),
        format!("ID     {}", d.id),
        "Services".into(),
    ];
    if let Some(plan) = &i.launch {
        let mut extra = vec![];
        for (k, v) in [
            ("Branch", &plan.branch),
            ("Manager", &plan.manager),
            ("Build", &plan.build),
            ("Start", &plan.start),
        ] {
            if let Some(v) = v {
                extra.push(format!("{k:10}{v}"))
            }
        }
        lines.splice(8..8, extra);
    }
    lines.extend(
        d.services
            .iter()
            .map(|s| format!("{} {}", s.spec.kind.provider().title, s.spec.version)),
    );
    lines.push("I   Inspect current source".into());
    lines
}
fn padded(v: &str, w: usize) -> String {
    let safe = clean(v);
    let truncated = console::truncate_str(&safe, w, "~");
    format!(
        "{}{}",
        truncated,
        " ".repeat(w.saturating_sub(truncated.width()))
    )
}
fn table(
    f: &mut Frame<'_>,
    a: &mut App,
    r: Rect,
    labels: &[&str],
    widths: &[usize],
    rows: Vec<(Vec<String>, Color)>,
) {
    if r.height < 2 {
        return;
    }
    let t = a.theme;
    let mut used = 1;
    let mut n = 0;
    for w in widths {
        if used + w + 1 > r.width as usize {
            break;
        }
        used += w + 1;
        n += 1;
    }
    let format = |values: &[String], color, active: bool, heading: bool| {
        let mut spans = vec![Span::raw(" ")];
        for (i, (v, w)) in values.iter().zip(widths).take(n).enumerate() {
            let mut value = Span::raw(padded(v, *w));
            if heading {
                value = value.fg(t.muted).bold()
            } else if i == 0 {
                value = value.fg(color).bold()
            } else if i != 1 && !active {
                value = value.fg(t.secondary)
            }
            spans.extend([value, Span::raw(" ")]);
        }
        Line::from(spans)
    };
    line(
        f,
        r,
        0,
        format(
            &labels.iter().map(|n| n.to_string()).collect::<Vec<_>>(),
            t.muted,
            false,
            true,
        ),
    );
    if rows.is_empty() {
        line(f, r, 2, Line::from(" No matching entries".fg(t.secondary)));
        return;
    }
    let start = a.row.saturating_sub(r.height as usize - 2);
    for (idx, (cells, c)) in rows
        .into_iter()
        .enumerate()
        .skip(start)
        .take(r.height as usize - 1)
    {
        let active = idx == a.row;
        let row = Rect::new(r.x, r.y + 1 + (idx - start) as u16, r.width, 1);
        a.hits.rows.push((row, idx));
        f.render_widget(
            Paragraph::new(format(&cells, c, active, false))
                .style(selected(t, active && !a.sidebar)),
            row,
        );
    }
}
pub fn applications(f: &mut Frame<'_>, a: &mut App, r: Rect) {
    let t = a.theme;
    let rows = a
        .rows()
        .iter()
        .filter_map(|(name, _)| {
            let i = a.data.instances.iter().find(|v| v.name == *name)?;
            let m = a.data.app(name);
            let status_value = a.status(i);
            Some((
                vec![
                    format!("{status_value:?}"),
                    name.to_owned(),
                    i.framework
                        .as_ref()
                        .map(|name| format!("{}{name}", t.icons.slot(Icon::stack(name))))
                        .unwrap_or_else(|| "-".into()),
                    i.runtime.clone(),
                    i.deployment.external_port.to_string(),
                    pct(m.and_then(|v| v.cpu)),
                    bytes(m.and_then(|v| v.memory)),
                    span(m.and_then(|v| v.uptime)),
                ],
                status(t, status_value),
            ))
        })
        .collect();
    table(
        f,
        a,
        r,
        &[
            "STATE",
            "NAME",
            "FRAMEWORK",
            "RUNTIME",
            "PORT",
            "CPU",
            "MEMORY",
            "UPTIME",
        ],
        &[9, if r.width > 95 { 21 } else { 14 }, 12, 12, 5, 7, 10, 9],
        rows,
    );
}
pub fn render(f: &mut Frame<'_>, a: &mut App, r: Rect) {
    let t = a.theme;
    let about = a.screen == Screen::Settings && (31..=33).contains(&a.row);
    let details_width = if a.screen != Screen::Settings && a.selected().is_none() {
        0
    } else if f.area().width >= 160 {
        41
    } else if f.area().width >= 120 || a.screen == Screen::Settings && f.area().width >= 100 {
        31
    } else if about {
        19
    } else {
        0
    };
    let [left, right] = Layout::horizontal([Min(1), Length(details_width)]).areas(r);
    let mut area = left.inner(Margin::new(1, 0));
    if a.running_only && matches!(a.screen, Screen::Applications | Screen::Services) {
        line(
            f,
            area,
            0,
            Line::from(" Running only   F  Show all".fg(t.secondary_accent)),
        );
        area.y += 1;
        area.height = area.height.saturating_sub(1);
    }
    let mut details = a
        .selected()
        .map(|i| super::details(i, a.data.app(&i.name)))
        .unwrap_or_default();
    let mut subtitle = "Selected";
    match a.screen {
        Screen::Applications => {
            if a.data.instances.is_empty() {
                empty(
                    f,
                    area,
                    "No applications yet",
                    "N   Add your first project",
                    t,
                )
            } else {
                applications(f, a, area)
            }
        }
        Screen::Services => {
            let mut rows = Vec::new();
            for (name, k) in a.rows() {
                let Some(kind) = k else {
                    if a.name.as_ref() == Some(&name) {
                        subtitle = "Selected parent";
                        details = vec![
                            name.clone(),
                            "No managed services".into(),
                            "N   Add service".into(),
                        ];
                    }
                    rows.push((vec!["-".into(), "None".into(), "-".into(), name], t.muted));
                    continue;
                };
                let Some(i) = a.data.instances.iter().find(|i| i.name == name) else {
                    continue;
                };
                let Some(s) = i
                    .deployment
                    .services
                    .iter()
                    .find(|s| s.spec.kind.name() == kind)
                else {
                    continue;
                };
                let p = s.spec.kind.provider();
                let m = a.data.service(&name, &kind);
                let state = m.map(|m| m.status).unwrap_or(Status::Unknown);
                let health = m
                    .and_then(|m| m.health.clone())
                    .unwrap_or_else(|| "-".into());
                if a.name.as_ref() == Some(&name) && a.service.as_ref() == Some(&kind) {
                    subtitle = "Connection";
                    details = vec![
                        format!("{} {}", p.title, s.spec.version),
                        format!("Parent    {name}"),
                        format!("Health    {health}"),
                        format!("Host      {}:{}", p.name, p.port),
                        format!("Database  {}", s.spec.database),
                        "Internal network only".into(),
                        format!("Storage   {}", bytes(m.and_then(|v| v.storage))),
                        format!("Uptime    {}", span(m.and_then(|v| v.uptime))),
                        String::new(),
                        "Bindings".into(),
                    ];
                    details.extend(s.bindings.keys().map(|v| format!("{v}   ********")));
                }
                rows.push((
                    vec![
                        format!("{state:?}"),
                        format!("{}{}", t.icons.slot(Icon::stack(p.title)), p.title),
                        s.spec.version.clone(),
                        name,
                        health,
                        p.port.to_string(),
                        pct(m.and_then(|v| v.cpu)),
                        bytes(m.and_then(|v| v.memory)),
                        bytes(m.and_then(|v| v.storage)),
                        span(m.and_then(|v| v.uptime)),
                    ],
                    status(t, state),
                ))
            }
            if rows.is_empty() {
                empty(
                    f,
                    area,
                    "No managed services",
                    if a.selected().is_some() {
                        "Select an app, then press N to add a service."
                    } else {
                        "Add an application before attaching a service."
                    },
                    t,
                )
            } else {
                table(
                    f,
                    a,
                    area,
                    &[
                        "STATE", "SERVICE", "VERSION", "PARENT", "HEALTH", "PORT", "CPU", "MEMORY",
                        "STORAGE", "UPTIME",
                    ],
                    &[9, 12, 7, 13, 9, 5, 7, 9, 9, 8],
                    rows,
                )
            }
        }
        Screen::Environment => {
            let mut rows = Vec::new();
            if let Some(i) = a.selected() {
                let keys = a.keys();
                for k in keys {
                    let v = i.environment.get(&k);
                    let saved = i.keys.contains(&k);
                    let required = v.is_some_and(|v| v.required);
                    let changed = a.edits.get(&k);
                    let present =
                        changed.map_or(saved, |v| v.as_ref().is_some_and(|s| !s.is_empty()));
                    let secret = v.is_some_and(|v| v.secret) || capsule_security::secret(&k);
                    let text = if changed.is_some() {
                        if a.generated.contains(&k) {
                            "Generated"
                        } else if present {
                            "Modified"
                        } else {
                            "Removed"
                        }
                    } else if present {
                        if v.is_some_and(|v| v.state == "Managed") {
                            "Managed"
                        } else {
                            "Saved"
                        }
                    } else {
                        "Missing"
                    };
                    let source = v
                        .and_then(|v| v.sources.first())
                        .cloned()
                        .unwrap_or_else(|| "Editor".into());
                    let color = if required && !present {
                        t.error
                    } else if changed.is_some() {
                        t.warning
                    } else if present {
                        t.success
                    } else {
                        t.muted
                    };
                    rows.push((
                        vec![
                            text.to_string(),
                            k,
                            if present { "********" } else { "-" }.into(),
                            if required { "Yes" } else { "-" }.into(),
                            if secret { "Yes" } else { "-" }.into(),
                            source,
                        ],
                        color,
                    ))
                }
            }
            if rows.is_empty() {
                empty(
                    f,
                    area,
                    "No variables to display",
                    if a.selected().is_some() {
                        "N   New variable     I   Import file"
                    } else {
                        "Choose an application in Projects."
                    },
                    t,
                )
            } else {
                table(
                    f,
                    a,
                    area,
                    &[
                        "STATUS", "VARIABLE", "VALUE", "REQUIRED", "SECRET", "SOURCE",
                    ],
                    &[10, 23, 9, 8, 6, 16],
                    rows,
                )
            }
            subtitle = "Review";
            details = vec![
                format!("{} pending changes", a.edits.len()),
                "Values hidden".into(),
                "W  Apply after review".into(),
                "U  Undo selected edit".into(),
                "Shift+V  Reveal saved value".into(),
                "H  View sources".into(),
                String::new(),
                "Leaving discards edits.".into(),
            ];
        }
        Screen::Settings => {
            settings(f, a, area);
            if about {
                subtitle = "About";
                details = vec![
                    format!("Capsule {}", env!("CARGO_PKG_VERSION")),
                    "MIT license".into(),
                    String::new(),
                    std::env::consts::OS.into(),
                    std::env::consts::ARCH.into(),
                ];
            } else {
                subtitle = "Preferences";
                details = vec![
                    "Enter   Change setting".into(),
                    "D       Run diagnostics".into(),
                    String::new(),
                    "UI preferences".into(),
                    "ui.toml under cap config path".into(),
                    String::new(),
                    "Changing provider disables AI until re-enabled.".into(),
                    "Use cap ai setup for credentials or a custom endpoint.".into(),
                    String::new(),
                    "Policies always apply.".into(),
                ];
            }
        }
        _ => {}
    }
    if right.width > 0 {
        f.render_widget(Block::default().bg(t.surface), right);
        let pane = right.inner(Margin::new(2, 1));
        line(f, pane, 0, Line::from(subtitle.fg(t.text).bold()));
        let mut offset = 2;
        if about
            && a.prefs.mascot
            && !t.ascii
            && t.accent != Color::Reset
            && !matches!(
                t.icons,
                crate::icons::Mode::Ascii | crate::icons::Mode::None
            )
        {
            crate::icons::mascot(f, Rect::new(pane.x, pane.y + offset, 12, 6), &t);
            offset += 7;
        }
        let r = Rect::new(
            pane.x,
            pane.y + offset,
            pane.width,
            pane.height.saturating_sub(offset),
        );
        let text = details
            .iter()
            .map(|v| clean(v))
            .collect::<Vec<_>>()
            .join("\n");
        f.render_widget(
            Paragraph::new(text)
                .fg(t.secondary)
                .wrap(Wrap { trim: false }),
            r,
        )
    }
}
fn settings(f: &mut Frame<'_>, a: &mut App, r: Rect) {
    let t = a.theme;
    let rows = a.settings_rows();
    let height = usize::from(r.height);
    let start = a
        .row
        .saturating_add(3)
        .saturating_sub(height)
        .min(rows.len().saturating_sub(height));
    let mut previous = "";
    for (i, text) in rows.iter().enumerate().skip(start).take(height) {
        let row = Rect::new(r.x, r.y + (i - start) as u16, r.width, 1);
        let (group, value) = text.split_once(' ').unwrap_or(("", text));
        let active = i == a.row;
        let heading = if group == previous { "" } else { group };
        previous = group;
        let content = Line::from(vec![
            format!(" {heading:<13}").fg(if active { t.accent } else { t.muted }),
            Span::raw(clean(value.trim_start())),
        ]);
        f.render_widget(
            Paragraph::new(content).style(selected(t, active && !a.sidebar)),
            row,
        );
        a.hits.rows.push((row, i));
    }
}

pub(super) fn scrolling(
    f: &mut Frame<'_>,
    a: &mut App,
    r: Rect,
    rows: Vec<(String, Color)>,
    row: usize,
) {
    let start = row.saturating_sub(r.height.saturating_sub(1) as usize);
    for (i, (v, c)) in rows
        .into_iter()
        .enumerate()
        .skip(start)
        .take(r.height as usize)
    {
        let rr = Rect::new(r.x, r.y + (i - start) as u16, r.width, 1);
        let style = if i == row {
            selected(a.theme, true)
        } else {
            Style::new().fg(c)
        };
        f.render_widget(
            Paragraph::new(format!(
                " {} {}",
                if i == row { ">" } else { " " },
                clean(&v)
            ))
            .style(style),
            rr,
        );
        a.hits.rows.push((rr, i))
    }
}
fn empty(f: &mut Frame<'_>, r: Rect, name: &str, hint: &str, t: Theme) {
    let y = r.height.saturating_sub(3) / 2;
    line(
        f,
        r,
        y,
        Line::from(name.to_string().fg(t.text).bold()).centered(),
    );
    line(
        f,
        r,
        y + 2,
        Line::from(hint.to_string().fg(t.accent)).centered(),
    )
}
