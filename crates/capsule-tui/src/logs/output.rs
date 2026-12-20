use anyhow::{Result, ensure};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender},
};
use uuid::Uuid;

fn export(root: &Path, lines: &str) -> Result<PathBuf> {
    let dir = root.join("exports");
    fs::create_dir_all(&dir)?;
    let meta = fs::symlink_metadata(&dir)?;
    ensure!(
        meta.is_dir() && !capsule_security::is_link(&meta),
        "Invalid export directory"
    );
    let file = dir.join(format!("logs-{}.log", Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut writer = options.write(true).create_new(true).open(&file)?;
    writer.write_all(lines.as_bytes())?;
    writer.sync_all()?;
    Ok(file)
}

struct Worker {
    send: SyncSender<(bool, String)>,
    results: Receiver<String>,
}
impl Worker {
    fn new() -> std::io::Result<Self> {
        let (send, tasks) = mpsc::sync_channel::<(bool, String)>(1);
        let (done, results) = mpsc::sync_channel(2);
        std::thread::Builder::new()
            .name("log-output".into())
            .spawn(move || {
                let mut clipboard = None;
                while let Ok((save, lines)) = tasks.recv() {
                    let status = if save {
                        match capsule_core::store::root().and_then(|root| export(&root, &lines)) {
                            Ok(file) => format!(
                                "Exported {}",
                                capsule_security::clean(&file.display().to_string())
                            ),
                            Err(_) => "Export failed. Check the Capsule exports directory.".into(),
                        }
                    } else {
                        if clipboard.is_none() {
                            clipboard = arboard::Clipboard::new().ok();
                        }
                        if clipboard
                            .as_mut()
                            .is_some_and(|c| c.set_text(lines).is_ok())
                        {
                            "Copied sanitized selection".into()
                        } else {
                            "Clipboard unavailable. Press o to export.".into()
                        }
                    };
                    if done.send(status).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { send, results })
    }
}
#[derive(Default)]
pub(super) struct Output(Option<Worker>);
impl Output {
    pub fn submit(&mut self, save: bool, lines: String) -> &'static str {
        if lines.is_empty() {
            return "No matching records";
        }
        if self.0.is_none() {
            self.0 = Worker::new().ok()
        }
        let Some(worker) = &self.0 else {
            return "Output worker unavailable";
        };
        if worker.send.try_send((save, lines)).is_err() {
            "Output busy. Retry shortly."
        } else if save {
            "Exporting filtered logs"
        } else {
            "Copying selection"
        }
    }
    pub fn poll(&self) -> Option<String> {
        self.0.as_ref()?.results.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exports_are_distinct_private_files() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let first = export(directory.path(), "one")?;
        let second = export(directory.path(), "two")?;
        assert_ne!(first, second);
        assert_eq!(fs::read_to_string(&first)?, "one");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(first)?.permissions().mode() & 0o077, 0);
        }
        Ok(())
    }
}
