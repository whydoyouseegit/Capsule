//! Failure reports outlive failed operations. Keep origin paths off the wire.
use super::worker::{Task, home};
use crate::theme::Theme;
use anyhow::{Result, ensure};
use capsule_core::store::Store;
use capsule_security as policy;
use crossterm::event::KeyCode;
use ratatui::{Frame, layout::Rect, style::Stylize, text::Line, widgets::Paragraph};
use serde_json::Value;
use std::{fs, path::Path};
use uuid::Uuid;

fn scan(dir: &Path, mut add: impl FnMut(&str, Value)) -> Result<()> {
    if !dir.try_exists()? {
        return Ok(());
    }
    let metadata = fs::symlink_metadata(dir)?;
    ensure!(
        metadata.is_dir() && !policy::is_link(&metadata),
        "Unsafe diagnostics directory"
    );
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|s| s != "json") {
            continue;
        }
        let Some(id) = path
            .file_stem()
            .and_then(|v| v.to_str())
            .filter(|v| Uuid::parse_str(v).is_ok())
        else {
            continue;
        };
        let m = fs::symlink_metadata(&path)?;
        if !m.is_file() || policy::is_link(&m) || m.len() > 2 << 20 {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&fs::read(&path)?) else {
            continue;
        };
        let d = &value["diagnostics"];
        if d["operation"] != id {
            continue;
        }
        if let Some(name) = d["name"].as_str().and_then(|s| policy::name(s).ok()) {
            add(&name, value)
        }
    }
    Ok(())
}

pub(super) fn latest(project: &str) -> Result<Value> {
    let mut latest = Value::Null;
    scan(&home()?.join("failures"), |name, v| {
        if project.eq_ignore_ascii_case(name)
            && v["timestamp"].as_u64() >= latest["timestamp"].as_u64()
        {
            latest = v
        }
    })?;
    ensure!(
        !latest.is_null(),
        "No instance or saved failure. Choose an application or press F for failures."
    );
    Ok(latest)
}

pub(crate) struct Picker {
    options: Vec<String>,
    task: Option<Task<Vec<String>>>,
    selected: usize,
    notice: String,
}
impl Picker {
    pub fn open() -> Self {
        let task = Task::spawn("Reading reports", |cancel| {
            let mut list = Vec::new();
            scan(&home()?.join("failures"), |name, _| {
                list.push(name.to_string())
            })?;
            list.sort();
            list.dedup();
            let store = Store::open()?;
            let mut names = vec![];
            for name in list {
                if !cancel.is_cancelled() && store.lookup(&name)?.is_none() {
                    names.push(name);
                }
            }
            ensure!(
                !names.is_empty(),
                "No saved failures outside the application list."
            );
            Ok(names)
        });
        Self {
            options: Vec::new(),
            task: Some(task),
            selected: 0,
            notice: "Reading reports...".into(),
        }
    }
    pub fn tick(&mut self) -> bool {
        let Some(result) = self.task.as_ref().and_then(Task::poll) else {
            return false;
        };
        self.task = None;
        match result {
            Ok(names) => {
                self.options = names;
                self.notice.clear()
            }
            Err(e) => self.notice = e,
        }
        true
    }
    pub fn select(&mut self, key: KeyCode) -> Option<String> {
        match key {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => {
                self.selected = (self.selected + 1).min(self.options.len().saturating_sub(1))
            }
            KeyCode::Enter => return self.options.get(self.selected).cloned(),
            _ => {}
        }
        None
    }
    pub fn render(&self, f: &mut Frame<'_>, area: Rect, t: &Theme) {
        let mut lines = vec![
            Line::from("Saved failures").fg(t.accent).bold(),
            Line::from("Up/Down  Navigate    Enter  Open    Esc  Cancel").fg(t.muted),
        ];
        if !self.notice.is_empty() {
            lines.push(Line::from(self.notice.as_str()).fg(t.warning));
        }
        let skip = (self.selected + 3).saturating_sub(area.height as usize);
        for (i, s) in self
            .options
            .iter()
            .enumerate()
            .skip(skip)
            .take(area.height as usize)
        {
            lines.push(if i == self.selected {
                Line::from(format!(" > {s}")).fg(t.accent).bg(t.elevated)
            } else {
                Line::from(format!("   {s}")).fg(t.secondary)
            });
        }
        f.render_widget(Paragraph::new(lines), area)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_matching_operation_ids_are_selectable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let id = Uuid::new_v4();
        let data = serde_json::json!({"diagnostics":{"name":"preview","operation":id.to_string()}});
        for n in [id, Uuid::new_v4()] {
            fs::write(dir.path().join(format!("{n}.json")), data.to_string())?;
        }
        let mut names = vec![];
        scan(dir.path(), |name, _| names.push(name.to_string()))?;
        assert_eq!(names, ["preview"]);
        Ok(())
    }
}
