use super::*;
use capsule_tui::{
    Options,
    theme::{self, Settings},
};

pub fn interactive(ui: &Ui) -> Result<()> {
    ensure!(
        ui.interactive,
        "Command Center needs an interactive terminal. Use cap ls, cap services or cap inspect SOURCE instead"
    );
    Ok(())
}
pub fn after_launch(
    ui: &Ui,
    instance: Option<String>,
    offline: bool,
    no_color: bool,
) -> Result<()> {
    open(
        ui,
        Options {
            instance,
            screen: Some("applications".into()),
            offline,
            no_color,
            ..Default::default()
        },
    )
}
pub fn open(ui: &Ui, mut options: Options) -> Result<()> {
    interactive(ui)?;
    options.setup = Some(setup);
    tokio::task::block_in_place(|| capsule_tui::run(options, assisted))
}

fn setup(offline: bool) -> Result<()> {
    let ui = Ui::new(false, false, false, false, false);
    let ai = args::Intelligence {
        local_only: offline,
        ..Default::default()
    };
    let mut pipe = Pipeline::new(&ui);
    tokio::runtime::Handle::current().block_on(intelligence::admin(
        &ui,
        &mut pipe,
        &ai,
        Some(args::AiAction::Setup(args::Setup::default())),
    ))?;
    Ok(())
}

pub fn icons(ui: &Ui, mode: Option<String>) -> Result<(Value, bool)> {
    use capsule_tui::icons::{Icon, Mode};
    let mut settings = Settings::read()?;
    if let Some(value) = mode {
        let next = Mode::parse(&value)?;
        if next == Mode::Nerd && settings.icon_mode() != Mode::Nerd && !ui.json {
            ui.field(
                "Nerd Font preview",
                &[
                    Icon::Capsule,
                    Icon::Folder,
                    Icon::Docker,
                    Icon::Node,
                    Icon::Ai,
                ]
                .map(|i| format!("{} {}", next.glyph(i), i.label()))
                .join("   "),
            );
            ui.message("If the symbols look wrong, run cap config icons unicode.");
        }
        settings.set_icons(next);
        settings.save()?;
    }
    let mode = settings.icon_mode();
    ui.field("Icons", mode.name());
    ok(json!({"mode":mode.name(),"sample":mode.glyph(Icon::Capsule)}))
}
fn assisted(
    req: &mut Request,
    recover: bool,
    browser: bool,
    attempts: u32,
    history: bool,
) -> Result<String> {
    let ui = Ui::new(false, false, false, false, false);
    let ai = args::Intelligence {
        ai: true,
        local_only: req.offline,
        auto_fix: recover,
        max_attempts: recover.then_some(attempts),
        no_history: !history,
        ..Default::default()
    };
    let mut pipe = Pipeline::new(&ui);
    let (result, success) = tokio::runtime::Handle::current().block_on(intelligence::launch(
        &ui, &mut pipe, &ai, req, browser, true, false,
    ))?;
    ensure!(success, "Assisted launch failed. Check cap diagnose");
    Ok(result["name"]
        .as_str()
        .context("No registered instance returned")?
        .to_owned())
}
pub fn theme(ui: &Ui, action: args::Theme, no_color: bool) -> Result<(Value, bool)> {
    use args::Theme::*;
    match action {
        List => {
            let names = theme::list();
            for n in &names {
                ui.message(n)
            }
            ok(names)
        }
        Path => {
            let p = theme::directory()?;
            std::fs::create_dir_all(&p)?;
            ui.message(&p.display().to_string());
            ok(p)
        }
        Current => {
            let mut s = Settings::read().unwrap_or_default();
            if theme::load(&s.theme, &s.colors, s.ascii, no_color).is_err() {
                s.theme = Settings::default().theme
            }
            ui.message(&s.theme);
            ok(s.theme)
        }
        Set { name } => {
            let mut s = Settings::read()?;
            theme::load(&name, &s.colors, s.ascii, no_color)?;
            s.theme = name;
            s.save()?;
            ui.field("Theme", &s.theme);
            ok(s.theme)
        }
        Preview { theme } => {
            open(
                ui,
                Options {
                    preview: true,
                    theme,
                    no_color,
                    ..Default::default()
                },
            )?;
            ok(())
        }
    }
}
