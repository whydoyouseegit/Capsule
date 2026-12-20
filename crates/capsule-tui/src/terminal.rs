use crate::{
    Assisted,
    actions::Job,
    app::{App, Screen},
    draw,
    jobs::{self, Done, Event},
    monitor,
};
use anyhow::Result;
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event as Input, KeyEventKind,
    },
    execute,
    style::{Attribute, ResetColor, SetAttribute},
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{Terminal, backend::CrosstermBackend};
use std::{
    io::{self, Write},
    sync::mpsc,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

// Use the same ordered commands for the WinAPI and ANSI paths. Reset the
// cursor on both screens because terminals disagree on saved cursor state.
macro_rules! restore_commands {
    ($emit:ident, $mouse:expr) => {{
        if $mouse {
            $emit!(DisableMouseCapture);
        }
        $emit!(DisableBracketedPaste);
        $emit!(SetAttribute(Attribute::Reset));
        $emit!(ResetColor);
        $emit!(Show);
        $emit!(LeaveAlternateScreen);
        $emit!(Show);
    }};
}
fn restore(out: &mut impl Write, mouse: bool) {
    macro_rules! send {
        ($c:expr) => {
            let _ = execute!(out, $c);
        };
    }
    restore_commands!(send, mouse);
    let _ = out.flush();
}
struct Guard {
    mouse: bool,
    active: bool,
}
impl Guard {
    fn enter(&mut self, mouse: bool) -> Result<()> {
        terminal::enable_raw_mode()?;
        self.active = true;
        self.mouse = mouse;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            Hide,
            terminal::Clear(terminal::ClearType::All),
            MoveTo(0, 0),
            EnableBracketedPaste
        )?;
        if mouse {
            execute!(io::stdout(), EnableMouseCapture)?
        }
        Ok(())
    }
    fn leave(&mut self) {
        if self.active {
            self.active = false;
            restore(&mut io::stdout(), self.mouse);
            let _ = terminal::disable_raw_mode();
        }
    }
    fn mouse(&mut self, on: bool) -> Result<()> {
        if on != self.mouse {
            self.mouse = on;
            if on {
                execute!(io::stdout(), EnableMouseCapture)?
            } else {
                execute!(io::stdout(), DisableMouseCapture)?
            }
        }
        Ok(())
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.leave()
    }
}
struct Shared(CancellationToken);

// ConPTY translates ASCII control codes through the active keyboard layout.
// Normalize only shortcuts, preserving literal input, paste and AltGr.
fn shortcut(mut key: event::KeyEvent) -> event::KeyEvent {
    use event::{KeyCode::Char, KeyModifiers};
    if key.modifiers == KeyModifiers::CONTROL {
        key.code = match key.code {
            Char('с' | 'С' | 'C') => Char('c'),
            Char('з' | 'З' | 'P') => Char('p'),
            Char('г' | 'Г' | 'U') => Char('u'),
            Char('о' | 'О' | 'J') => Char('j'),
            Char('д' | 'Д' | 'L') => Char('l'),
            Char('к' | 'К' | 'R') => Char('r'),
            Char('щ' | 'Щ' | 'O') => Char('o'),
            Char('н' | 'Н' | 'Y') => Char('y'),
            Char('е' | 'Е' | 'T') => Char('t'),
            other => other,
        };
    }
    key
}
impl Drop for Shared {
    fn drop(&mut self) {
        self.0.cancel()
    }
}
pub fn run(app: &mut App, assisted: Assisted) -> Result<()> {
    let mut guard = Guard {
        mouse: false,
        active: false,
    };
    guard.enter(app.mouse())?;
    // The alternate screen starts at a known position. Terminal::clear would
    // request a cursor report that some Unix PTYs never answer.
    let mut term = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let (tx, rx) = mpsc::channel();
    let shared = Shared(CancellationToken::new());
    // Some consoles report an interrupt as an OS signal instead of a key event.
    let (interrupt_tx, interrupt_rx) = mpsc::sync_channel(1);
    let stopped = shared.0.child_token();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = stopped.cancelled() => break,
                signal = tokio::signal::ctrl_c() => {
                    if signal.is_err() { break }
                    let _ = interrupt_tx.try_send(());
                }
            }
        }
    });
    let mut rate = app.prefs.refresh_ms;
    let mut poll_token = shared.0.child_token();
    let mut snapshots =
        monitor::start_with_interval(poll_token.clone(), Duration::from_millis(rate));
    jobs::catalog(tx.clone(), app.prefs.prune);
    let mut dirty = true;
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut last_motion = last;
    while !app.exit {
        if interrupt_rx.try_recv().is_ok() {
            app.key(event::KeyEvent::new(
                event::KeyCode::Char('c'),
                event::KeyModifiers::CONTROL,
            ))?;
            dirty = true;
        }
        if rate != app.prefs.refresh_ms {
            rate = app.prefs.refresh_ms;
            poll_token.cancel();
            poll_token = shared.0.child_token();
            snapshots =
                monitor::start_with_interval(poll_token.clone(), Duration::from_millis(rate));
        }
        if snapshots.has_changed().unwrap_or(false) {
            let data = snapshots.borrow_and_update().clone();
            app.sync(data);
            dirty = true;
        }
        for e in rx.try_iter().take(128) {
            if matches!(e, Event::Done(Ok(Done::Launch(_))))
                || matches!(e, Event::Done(_))
                    && app
                        .busy
                        .as_ref()
                        .is_some_and(|(label, _, _)| label == "Prune cache")
            {
                jobs::catalog(tx.clone(), false);
            }
            app.receive(e);
            dirty = true
        }
        if app.exit {
            break;
        }
        dirty |= app.chat.tick();
        dirty |= app.patches.tick();
        if app.screen == Screen::Logs {
            dirty |= app.logs.tick()
        }
        if app
            .reveal
            .as_ref()
            .is_some_and(|(_, time)| time.elapsed() >= Duration::from_secs(8))
        {
            app.reveal = None;
            dirty = true
        }
        if let Some(job) = app.pending.take() {
            let cancel = shared.0.child_token();
            let label = job.title().to_string();
            tracing::debug!(operation=%label,"Starting UI operation");
            app.busy = Some((label, Instant::now(), cancel.clone()));
            if !matches!(job, Job::Doctor) {
                app.stages.clear()
            }
            if matches!(job, Job::Shell(..) | Job::Assisted(..) | Job::Setup) {
                drop(term);
                guard.leave();
                let result = match job {
                    Job::Setup => match app.options.setup {
                        Some(setup) => setup(app.options.offline).map(|()| {
                            app.reload_settings();
                            app.chat.home_configure(&app.ai, app.options.offline);
                            Done::Message("Intelligence configured".into())
                        }),
                        None => anyhow::bail!("Configure a provider with cap ai setup"),
                    },
                    Job::Shell(i, k, connect) => tokio::runtime::Handle::current()
                        .block_on(jobs::shell(&i, k, connect))
                        .map(|_| Done::Message("Returned from container".into())),
                    Job::Assisted(mut req, fix, browser) => assisted(
                        &mut req,
                        fix,
                        browser,
                        app.prefs.attempts,
                        app.prefs.history,
                    )
                    .map(Done::Launch),
                    _ => unreachable!(),
                };
                let _ = interrupt_rx.try_recv();
                guard.enter(app.mouse())?;
                term = Terminal::new(CrosstermBackend::new(io::stdout()))?;
                app.receive(Event::Done(result));
            } else {
                jobs::spawn(job, app.options.offline, tx.clone(), cancel)
            }
            dirty = true;
        }
        let active = app.busy.is_some() || app.chat.busy() || app.patches.busy();
        if active
            && last_motion.elapsed()
                >= Duration::from_millis(if app.animation() { 100 } else { 1000 })
        {
            last_motion = Instant::now();
            app.cycle = app.cycle.wrapping_add(1);
            dirty = true;
        }
        if let Some(start) = app.palette_opened {
            dirty = true;
            if start.elapsed().as_millis() >= 115
                || !matches!(app.modal, Some(crate::forms::Dialog::Palette(..)))
            {
                app.palette_opened = None;
            }
        }
        guard.mouse(app.mouse())?;
        if dirty && last.elapsed() >= Duration::from_millis(34) {
            term.draw(|f| draw::render(f, app))?;
            last = Instant::now();
            dirty = false;
        }
        let wait = if dirty {
            Duration::from_millis(34).saturating_sub(last.elapsed())
        } else if active || app.screen == Screen::Logs {
            Duration::from_millis(42)
        } else {
            Duration::from_millis(120)
        };
        if !event::poll(wait)? {
            continue;
        }
        let input = match event::read()? {
            Input::Key(k) if k.kind == KeyEventKind::Release => continue,
            Input::Key(k) => Input::Key(shortcut(k)),
            other => other,
        };
        let size = term.size()?;
        if (size.width < 80 || size.height < 20) && !matches!(input, Input::Resize(..)) {
            if let Input::Key(k) = input
                && (k.code == event::KeyCode::Char('q')
                    || k.code == event::KeyCode::Char('\x03')
                    || matches!(k.code, event::KeyCode::Char('c' | 'C'))
                        && k.modifiers.contains(event::KeyModifiers::CONTROL))
            {
                if let Some((_, _, cancel)) = &app.busy {
                    cancel.cancel()
                } else if app.patches.busy() {
                    app.patches.cancel()
                } else if app.chat.busy() {
                    app.chat.cancel()
                } else {
                    app.exit = true
                }
            }
            continue;
        }
        let result = match input {
            Input::Key(k) => app.key(k),
            Input::Mouse(m) if app.mouse() => app.mouse_event(m),
            Input::Paste(v) => {
                app.paste(&v);
                Ok(())
            }
            Input::Resize(..) => {
                term.autoresize()?;
                Ok(())
            }
            _ => continue,
        };
        if let Err(e) = result {
            app.notify(
                capsule_context::Redactor::new(&[]).clean(&e.to_string()),
                true,
            )
        }
        dirty = true;
    }
    app.logs.close();
    Ok(())
}
#[cfg(test)]
mod tests {
    #[test]
    fn conpty_control_codes_survive_layout_translation() {
        use super::{
            event::{KeyCode::Char, KeyEvent, KeyModifiers},
            shortcut,
        };
        for (physical, command) in [('з', 'p'), ('с', 'c'), ('г', 'u'), ('о', 'j')] {
            let key = KeyEvent::new(Char(physical), KeyModifiers::CONTROL);
            assert_eq!(shortcut(key).code, Char(command));
            for modifier in [
                KeyModifiers::NONE,
                KeyModifiers::CONTROL | KeyModifiers::ALT,
            ] {
                let literal = KeyEvent::new(Char(physical), modifier);
                assert_eq!(shortcut(literal), literal);
            }
        }
    }
    #[test]
    fn restoration_writes_cleanup_in_order() {
        use super::*;
        let mut s = String::new();
        macro_rules! record {
            ($c:expr) => {
                let _ = crossterm::Command::write_ansi(&$c, &mut s);
            };
        }
        restore_commands!(record, true);
        assert!(
            s.contains("?25h")
                && s.contains("?1049l")
                && s.contains("?2004l")
                && s.contains("?1000l")
        );
    }
}
