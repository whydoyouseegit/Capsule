use super::{
    Options,
    app::{App, SCREENS, Screen},
    draw,
    forms::{Dialog, Input},
    monitor::Snapshot,
    theme::Settings,
};
use anyhow::Result;
use capsule_core::store::Instance;
use crossterm::event::{
    KeyCode as K, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{Terminal, backend::TestBackend};
use serde_json::json;
use std::sync::Arc;

fn app() -> Result<App> {
    App::configured(
        Options {
            no_color: true,
            no_animation: true,
            ..Default::default()
        },
        Settings {
            screen: "dashboard".into(),
            ..Settings::default()
        },
        Default::default(),
        "No requests".into(),
        None,
    )
}
fn call(a: &mut App, code: K) -> Result<()> {
    a.key(KeyEvent::new(code, KeyModifiers::NONE))
}
#[test]
fn interrupt_exits_idle_or_cancels_the_active_job() -> Result<()> {
    let mut a = app()?;
    let token = tokio_util::sync::CancellationToken::new();
    a.busy = Some((
        "Collecting context".into(),
        std::time::Instant::now(),
        token.clone(),
    ));
    a.key(KeyEvent::new(K::Char('c'), KeyModifiers::CONTROL))?;
    assert!(token.is_cancelled() && !a.exit);
    a.busy = None;
    call(&mut a, K::Char('\x03'))?;
    assert!(a.exit);
    Ok(())
}
fn snap(a: &mut App, w: u16, h: u16) -> Result<String> {
    let mut term = Terminal::new(TestBackend::new(w, h))?;
    term.draw(|f| draw::render(f, a))?;
    let buffer = term.backend().buffer();
    let mut out = String::new();
    for y in 0..h {
        let mut row = String::new();
        for x in 0..w {
            row.push_str(buffer[(x, y)].symbol())
        }
        out.push_str(row.trim_end());
        out.push('\n')
    }
    Ok(out)
}
fn instance(name: &str) -> Result<Instance> {
    Ok(serde_json::from_value(json!({
    "name":name,"origin":{"source":"local","path":"."},"runtime":"Node.js 22","created_at":1,"status":"RUNNING","keys":["JWT_SECRET"],"environment":{"JWT_SECRET":{"secret":true,"required":true}},"persisted":false,"url":"http://127.0.0.1:8080",
    "deployment":{"id":name,"operation":name,"container_id":"app","relay_id":"relay","network_id":"net","image_id":"image","image_owned":true,"internal_port":80,"external_port":8080,"limits":{"cpu":1.0,"memory":1073741824_u64,"pids":256}}
    }))?)
}
fn saved(a: &mut App, names: &[&str]) -> Result<()> {
    let mut snapshot = Snapshot::default();
    for n in names {
        snapshot.instances.push(instance(n)?)
    }
    a.sync(Arc::new(snapshot));
    Ok(())
}
#[test]
fn dashboard_snapshot() -> Result<()> {
    let mut a = app()?;
    // The test switches the mode after startup, so resolve the icon set too.
    a.theme.ascii = true;
    a.theme.icons = a.prefs.icon_mode().resolved(a.theme.ascii);
    a.sync(Arc::default());
    let text = snap(&mut a, 80, 24)?;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/dashboard-80x24.txt");
    if std::env::var_os("CAPSULE_UPDATE_SNAPSHOTS").is_some() {
        std::fs::create_dir_all(
            path.parent()
                .ok_or_else(|| anyhow::anyhow!("Snapshot path"))?,
        )?;
        std::fs::write(&path, &text)?
    }
    assert_eq!(text, std::fs::read_to_string(path)?.replace("\r\n", "\n"));
    Ok(())
}
#[tokio::test]
async fn resizing_all_pages_and_empty_states() -> Result<()> {
    let mut a = app()?;
    a.sync(Arc::default());
    assert!(snap(&mut a, 120, 35)?.contains("Docker Engine unavailable"));
    for (w, h) in [
        (0, 0),
        (1, 1),
        (60, 12),
        (80, 24),
        (100, 30),
        (120, 35),
        (160, 45),
        (200, 60),
    ] {
        for s in SCREENS {
            a.screen = s;
            let text = snap(&mut a, w, h)?;
            if w >= 80 {
                assert!(
                    text.contains(if s == Screen::Home {
                        "Get started"
                    } else {
                        s.title()
                    }),
                    "{w} {s:?}"
                );
                if s == Screen::Dashboard {
                    assert!(text.contains("Your workspace is empty"))
                }
            }
        }
    }
    Ok(())
}
#[test]
fn name_survives_refresh_filter_and_click() -> Result<()> {
    let mut a = app()?;
    saved(&mut a, &["alpha", "omega"])?;
    call(&mut a, K::Char('2'))?;
    call(&mut a, K::Down)?;
    saved(&mut a, &["a", "alpha", "omega"])?;
    assert_eq!(a.row, 2);
    assert_eq!(a.name.as_deref(), Some("omega"));
    let text = snap(&mut a, 160, 45)?;
    assert!(text.contains("Unknown"));
    let click = |r: ratatui::layout::Rect| MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: r.x,
        row: r.y,
        modifiers: KeyModifiers::NONE,
    };
    a.mouse_event(click(a.hits.rows[1].0))?;
    assert_eq!(a.name.as_deref(), Some("alpha"));
    call(&mut a, K::Char('/'))?;
    a.paste("omega");
    call(&mut a, K::Enter)?;
    assert_eq!(a.name.as_deref(), Some("omega"));
    call(&mut a, K::Tab)?;
    snap(&mut a, 160, 45)?;
    a.mouse_event(click(a.hits.nav[0].0))?;
    assert_eq!(a.screen, Screen::Dashboard);
    call(&mut a, K::Tab)?;
    call(&mut a, K::Down)?;
    call(&mut a, K::Enter)?;
    assert_eq!(a.screen, Screen::Applications);
    call(&mut a, K::Delete)?;
    assert!(matches!(a.modal, Some(Dialog::Confirm(..))));
    call(&mut a, K::Char('n'))?;
    assert!(a.pending.is_none());
    Ok(())
}
#[test]
fn service_creation_stays_with_empty_parent_and_rejects_replacement() -> Result<()> {
    use capsule_services::{Managed, Service};
    let mut a = app()?;
    let mut first = instance("alpha")?;
    let second = instance("omega")?;
    let db = Service::parse("postgres:17", "alpha")?;
    first
        .deployment
        .services
        .push(Managed::new(db.clone(), "database".into(), db.bindings()));
    let mut snapshot = Snapshot {
        instances: vec![first, second],
        ..Default::default()
    };
    a.sync(Arc::new(snapshot.clone()));
    call(&mut a, K::Char('2'))?;
    call(&mut a, K::Down)?;
    call(&mut a, K::Char('3'))?;
    a.sync(Arc::new(snapshot.clone()));
    assert_eq!(a.name.as_deref(), Some("omega"));
    let text = snap(&mut a, 160, 45)?;
    assert!(text.contains("No managed services") && text.contains("PostgreSQL"));
    assert!(a.service.is_none());
    assert!(call(&mut a, K::Delete).is_err());
    call(&mut a, K::Enter)?;
    a.paste("redis:7");
    call(&mut a, K::Enter)?;
    assert!(
        matches!(&a.modal,Some(Dialog::Confirm(_, job)) if matches!(job.as_ref(), crate::actions::Job::Service(i,_,true) if i.name=="omega"))
    );
    call(&mut a, K::Esc)?;
    call(&mut a, K::Char('n'))?;
    a.paste("redis:7");
    snapshot.instances[1].deployment.operation = "replacement".into();
    a.sync(Arc::new(snapshot));
    assert!(call(&mut a, K::Enter).is_err());
    assert!(a.pending.is_none() && a.modal.is_none());
    call(&mut a, K::Up)?;
    call(&mut a, K::Enter)?;
    let text = snap(&mut a, 120, 35)?;
    assert!(text.contains("postgres:5432") && text.contains("DATABASE_URL   ********"));
    Ok(())
}
#[test]
fn pending_secret_is_never_rendered_or_transferred() -> Result<()> {
    let mut a = app()?;
    saved(&mut a, &["alpha", "omega"])?;
    a.enter(Screen::Environment);
    a.input(Input::EnvValue("JWT_SECRET".into()), String::new());
    for c in "q7-secret-canary".chars() {
        call(&mut a, K::Char(c))?
    }
    assert!(!a.exit);
    assert!(!snap(&mut a, 120, 35)?.contains("canary"));
    call(&mut a, K::Enter)?;
    call(&mut a, K::Char('w'))?;
    let t = snap(&mut a, 120, 35)?;
    assert!(t.contains("********") && !t.contains("canary"));
    call(&mut a, K::Esc)?;
    call(&mut a, K::Char(']'))?;
    assert!(a.edits.is_empty());
    Ok(())
}
#[test]
fn grapheme_editing_and_long_names() -> Result<()> {
    let mut a = app()?;
    saved(&mut a, &[&"a".repeat(250)])?;
    a.enter(Screen::Applications);
    a.input(Input::Search, String::new());
    a.paste("a\u{301}");
    call(&mut a, K::Backspace)?;
    assert!(matches!(a.modal,Some(Dialog::Input(_,ref v)) if v.is_empty()));
    a.paste(&String::from_utf8_lossy(&[0xff, 0x1b, 0x07]));
    a.paste(&"長い".repeat(3000));
    let text = snap(&mut a, 80, 24)?;
    assert!(!text.contains('\x1b'));
    Ok(())
}
#[test]
fn switching_theme_and_cancelling_job() -> Result<()> {
    let mut a = app()?;
    a.preview();
    call(&mut a, K::Down)?;
    assert_eq!(a.prefs.theme, "midnight");
    call(&mut a, K::Esc)?;
    assert_eq!(a.prefs.theme, "capsule-native");
    let token = tokio_util::sync::CancellationToken::new();
    a.busy = Some(("work".into(), std::time::Instant::now(), token.clone()));
    a.key(KeyEvent::new(K::Char('c'), KeyModifiers::CONTROL))?;
    assert!(token.is_cancelled() && !a.exit);
    Ok(())
}
#[test]
fn palette_and_wizard_keep_state_on_back() -> Result<()> {
    let mut a = app()?;
    a.key(KeyEvent::new(K::Char('p'), KeyModifiers::CONTROL))?;
    a.paste("rnnew");
    call(&mut a, K::Enter)?;
    assert!(a.wizard.is_some());
    call(&mut a, K::Enter)?;
    a.paste("./app");
    call(&mut a, K::Enter)?;
    assert!(matches!(a.pending, Some(crate::actions::Job::Scan(..))));
    if let Some(w) = &mut a.wizard {
        w.page(crate::wizard::Page::Configure);
        w.fields[0] = "preview".into();
        w.row = crate::wizard::FIELDS.len() - 1;
    }
    call(&mut a, K::Enter)?;
    let w = a
        .wizard
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("Wizard closed"))?;
    assert!(w.request(&a.prefs, false)?.temporary);
    call(&mut a, K::Tab)?;
    call(&mut a, K::Esc)?;
    assert_eq!(
        a.wizard.as_ref().map(|w| w.fields[0].as_str()),
        Some("preview")
    );
    Ok(())
}

#[test]
fn home_edits_without_execution_and_keeps_launch_consent_separate() -> Result<()> {
    let mut a = app()?;
    a.enter(Screen::Home);
    a.sync(Arc::default());
    a.paste("/exit\n/doctor");
    assert!(!a.exit && a.pending.is_none());
    assert!(call(&mut a, K::Enter).is_err());
    assert!(!a.exit && a.pending.is_none());
    a.paste("Почему не работает сервер?");
    assert!(snap(&mut a, 80, 24)?.contains("Почему"));
    assert!(call(&mut a, K::Enter).is_err_and(|e| e.to_string().contains("/ai setup")));
    a.paste("/run ./examples/hello");
    call(&mut a, K::Enter)?;
    assert!(matches!(
        a.pending.take(),
        Some(crate::actions::Job::Scan(_, crate::wizard::Page::Configure))
    ));
    Ok(())
}
#[test]
fn home_project_selection_and_masked_history() -> Result<()> {
    let mut a = app()?;
    a.enter(Screen::Home);
    saved(&mut a, &["alpha", "omega"])?;
    a.paste("@om");
    call(&mut a, K::Tab)?;
    call(&mut a, K::Enter)?;
    assert_eq!(a.name.as_deref(), Some("omega"));
    a.paste("/remove omega");
    call(&mut a, K::Enter)?;
    assert!(matches!(a.modal, Some(Dialog::Confirm(..))));
    call(&mut a, K::Esc)?;
    a.paste("API_KEY=never-remember-this");
    assert!(call(&mut a, K::Enter).is_err());
    a.paste("/history");
    call(&mut a, K::Enter)?;
    let frame = snap(&mut a, 100, 30)?;
    assert!(frame.contains("Session history") && !frame.contains("never-remember"));
    assert!(a.pending.is_none());
    Ok(())
}
#[test]
fn running_application_render_fixture() -> Result<()> {
    use crate::{
        jobs::{Done, Event},
        monitor::Metrics,
    };
    let mut a = app()?;
    a.enter(Screen::Home);
    let mut snapshot = Snapshot::default();
    snapshot.instances.push(instance("fixture-web")?);
    snapshot.apps.insert(
        "fixture-web".into(),
        Metrics {
            status: capsule_core::store::Status::Running,
            ..Default::default()
        },
    );
    a.sync(Arc::new(snapshot));
    a.home.message(
        "Test fixture    /    Example launch events, no Docker execution".into(),
        false,
    );
    for line in [
        "Build image       Passed",
        "Start container   Passed",
        "HTTP readiness    200 OK",
    ] {
        a.receive(Event::Step(line.into()));
    }
    a.receive(Event::Done(Ok(Done::Launch("fixture-web".into()))));
    let frame = snap(&mut a, 100, 24)?;
    if let Some(path) = std::env::var_os("CAPSULE_RENDER_FIXTURE") {
        let mut output = std::fs::File::create_new(path)?;
        use std::io::Write;
        output.write_all(frame.as_bytes())?;
    }
    assert!(frame.contains("fixture-web is ready") && frame.contains("Open browser"));
    Ok(())
}
