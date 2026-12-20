//! Event-driven terminal adapter over the Capsule workspace.
mod actions;
mod app;
mod composer;
pub mod diff;
mod draw;
mod forms;
mod home;
pub mod icons;
pub mod intelligence;
mod jobs;
pub mod logs;
pub mod monitor;
mod settings;
mod terminal;
#[cfg(test)]
mod tests;
pub mod theme;
mod wizard;
use anyhow::{Result, ensure};
use capsule_core::Request;
use std::io::IsTerminal;

#[derive(Default)]
pub struct Options {
    pub setup: Option<fn(bool) -> Result<()>>,
    pub instance: Option<String>,
    pub screen: Option<String>,
    pub theme: Option<String>,
    pub no_animation: bool,
    pub no_mouse: bool,
    pub no_color: bool,
    pub offline: bool,
    pub preview: bool,
}
/// Handoff to the same assisted recovery controller that drives `run --ai`.
pub type Assisted = fn(&mut Request, bool, bool, u32, bool) -> Result<String>;

pub fn run(options: Options, assisted: Assisted) -> Result<()> {
    ensure!(
        std::io::stdin().is_terminal() && std::io::stdout().is_terminal(),
        "Command Center requires a terminal. Try cap ls"
    );
    let mut app = app::App::new(options)?;
    terminal::run(&mut app, assisted)
}
