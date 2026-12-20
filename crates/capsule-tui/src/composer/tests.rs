use super::*;
use KeyCode as K;
use anyhow::Result;
use ratatui::{Terminal, backend::TestBackend};

fn key(key: K) -> KeyEvent {
    KeyEvent::new(key, KeyModifiers::NONE)
}
fn ctrl(key: K) -> KeyEvent {
    KeyEvent::new(key, KeyModifiers::CONTROL)
}
fn preview(
    input: &mut Composer,
    w: u16,
    h: u16,
    choices: Choices<'_>,
    no_color: bool,
) -> Result<String> {
    let theme = crate::theme::load("capsule-native", "truecolor", false, no_color)?;
    let mut term = Terminal::new(TestBackend::new(w, h))?;
    term.draw(|f| {
        let height = input.height(w).min(h);
        input.render(f, Rect::new(0, h - height, w, height), &theme, choices);
    })?;
    let buf = term.backend().buffer();
    let mut grid = String::new();
    for y in 0..h {
        for x in 0..w {
            grid.push_str(buf[(x, y)].symbol());
        }
        grid.push('\n')
    }
    Ok(grid)
}
#[test]
fn editor_handles_utf8_words_combining_marks_and_safe_paste() {
    let mut e = Composer::default();
    let c = Choices::default();
    e.paste("Сервер запущен");
    e.edit(ctrl(K::Left), c);
    assert_eq!(&e.text()[e.input.cursor..], "запущен");
    e.edit(ctrl(K::Right), c);
    e.edit(ctrl(K::Backspace), c);
    assert_eq!(e.text(), "Сервер ");
    e.paste("a\u{301}");
    e.edit(key(K::Backspace), c);
    assert_eq!(e.text(), "Сервер ");
    e.paste("\u{1f1fa}\u{1f1f8}");
    e.edit(key(K::Backspace), c);
    assert_eq!(e.text(), "Сервер ");
    for k in [
        ctrl(K::Char('j')),
        KeyEvent::new(K::Enter, KeyModifiers::SHIFT),
        KeyEvent::new(K::Enter, KeyModifiers::ALT),
    ] {
        assert_eq!(e.edit(k, c), Outcome::None);
    }
    assert_eq!(e.height(80), 7);
    e.paste("второй");
    e.edit(key(K::Home), c);
    assert_eq!(&e.text()[e.input.cursor..], "второй");
    e.edit(key(K::End), c);
    assert_eq!(e.input.cursor, e.text().len());
    e.edit(ctrl(K::Char('u')), c);
    e.paste("/stop api\r\n/remove api\n\x1b\x07");
    assert_eq!(e.text(), "/stop api\n/remove api\n");
    assert!(e.history().is_empty());
    assert_eq!(e.edit(ctrl(K::Char('c')), c), Outcome::None);
    assert!(e.text().is_empty());
    assert_eq!(e.edit(ctrl(K::Char('c')), c), Outcome::Cancel);
}
#[test]
fn command_prefixes_projects_and_multi_mentions() {
    let apps = [
        ("alpha".into(), "Express".into(), "Stopped".into(), 3000),
        ("backend".into(), "Flask".into(), "Running".into(), 5000),
    ];
    let c = Choices {
        apps: &apps,
        selected: "backend",
        ..Choices::default()
    };
    let mut e = Composer::default();
    e.paste("/lo");
    e.edit(key(K::Tab), c);
    assert_eq!(e.text(), "/logs ");
    assert_eq!(e.edit(key(K::Enter), c), Outcome::Submit("/logs".into()));
    e.paste("/logs");
    e.edit(key(K::Tab), c);
    assert_eq!(e.text(), "/logs backend");
    e.clear();
    e.paste("@alp");
    e.edit(key(K::Tab), c);
    e.paste("и @b");
    e.edit(key(K::Enter), c);
    e.paste("сравни версии?");
    assert_eq!(e.text(), "@alpha и @backend сравни версии?");
    assert!(!e.menu_open());
    e.set("dev@example.org");
    assert!(!e.menu_open());
}
#[test]
fn search_recalls_without_executing_or_keeping_secrets() {
    let c = Choices::default();
    let mut e = Composer::default();
    for text in [
        "/inspect ./app",
        "/doctor",
        "/inspect ./app",
        "JWT_SECRET=never-recall",
        "Authorization: bearer secret",
        "/run https://private@example.com",
        "OPENAI_API_KEY=sample",
    ] {
        e.set(text);
        assert!(matches!(e.edit(key(K::Enter), c), Outcome::Submit(_)));
    }
    assert_eq!(e.history(), ["/doctor", "/inspect ./app"]);
    e.set("draft");
    e.edit(key(K::Up), c);
    assert_eq!(e.text(), "/inspect ./app");
    e.edit(key(K::Down), c);
    assert_eq!(e.text(), "draft");
    e.edit(ctrl(K::Char('r')), c);
    e.paste("dctr");
    assert_eq!(e.edit(key(K::Enter), c), Outcome::None);
    assert_eq!(e.text(), "/doctor");
    assert!(!e.menu_open());
}
#[test]
fn theme_cancel_and_model_completion() {
    let themes = ["capsule-native".into(), "dracula".into()];
    let models = ["local-8b".into()];
    let c = Choices {
        themes: &themes,
        models: &models,
        ..Choices::default()
    };
    let mut input = Composer::default();
    input.set("/them");
    assert_eq!(
        input.edit(key(K::Char('e')), c),
        Outcome::ThemePreview(themes[0].clone())
    );
    assert_eq!(
        input.edit(key(K::Down), c),
        Outcome::ThemePreview(themes[1].clone())
    );
    assert_eq!(input.edit(key(K::Esc), c), Outcome::ThemeCancel);
    input.set("/mode");
    assert_eq!(input.edit(key(K::Char('l')), c), Outcome::Models);
    assert_eq!(
        input.edit(key(K::Enter), c),
        Outcome::Submit("/model local-8b".into())
    );
}
#[test]
fn mouse_selects_a_completion_and_menus_fit_the_viewport() -> Result<()> {
    let mut input = Composer::default();
    let apps = [("backend".into(), "Django".into(), "Running".into(), 8000)];
    let c = Choices {
        apps: &apps,
        selected: "backend",
        ai: true,
        model: "demo",
        ..Choices::default()
    };
    for (w, h) in [(80, 24), (100, 30), (120, 35), (160, 45), (200, 60)] {
        input.set("/");
        let grid = preview(&mut input, w, h, c, true)?;
        assert!(grid.contains("Commands") && grid.contains("/run") && grid.contains("/logs"));
        assert_eq!(input.menu_hits.len(), 8);
        input.edit(key(K::Up), c);
        assert!(preview(&mut input, w, h, c, false)?.contains("/exit"));
        input.clear();
        preview(&mut input, w, h, c, false)?;
        let (hint, _) = input.hint_hits[1];
        let click_hint = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: hint.x + 1,
            row: hint.y,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(input.mouse(click_hint, c), Outcome::None);
        assert_eq!(input.text(), "@");
        let text = preview(&mut input, w, h, c, false)?;
        assert!(text.contains("@backend") && text.contains("Django") && text.contains(":8000"));
        let (r, _) = input.menu_hits[0];
        let event = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: r.x + 6,
            row: r.y,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(input.mouse(event, c), Outcome::None);
        assert_eq!(input.text(), "@backend ");
        input.set(&format!(
            "/inspect https://github.com/example/{}",
            "длинный".repeat(4_000)
        ));
        assert!(input.text().len() <= 16_384);
        assert_eq!(input.height(w), 9);
        preview(&mut input, w, h, c, false)?;
    }
    preview(&mut input, 0, 0, c, false)?;
    Ok(())
}
