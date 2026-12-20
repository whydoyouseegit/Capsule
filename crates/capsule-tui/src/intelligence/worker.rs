//! Bound blocking I/O and non-Send SQLite handles to one worker, never the renderer.
use anyhow::{Result, ensure};
use capsule_context::Redactor;
use capsule_security as policy;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};
use tokio_util::sync::CancellationToken;

pub(crate) fn home() -> Result<PathBuf> {
    let p = capsule_core::store::root()?.join("intelligence");
    ensure!(
        !p.try_exists()? || !policy::is_link(&std::fs::symlink_metadata(&p)?),
        "Unsafe Intelligence data directory"
    );
    Ok(p)
}

pub(crate) struct Task<T> {
    pub label: &'static str,
    cancel: CancellationToken,
    rx: Receiver<Result<T, String>>,
}

impl<T: Send + 'static> Task<T> {
    pub fn spawn(
        label: &'static str,
        work: impl FnOnce(CancellationToken) -> Result<T> + Send + 'static,
    ) -> Self {
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            let _ = tx.send(Err("Task requires an active Tokio runtime.".into()));
            return Self { label, cancel, rx };
        };
        handle.spawn_blocking(move || {
            if token.is_cancelled() {
                return;
            }
            let result =
                work(token).map_err(|e| policy::clean(&Redactor::new(&[]).clean(&e.to_string())));
            let _ = tx.send(result);
        });
        Self { label, cancel, rx }
    }
    pub fn poll(&self) -> Option<Result<T, String>> {
        match self.rx.try_recv() {
            Ok(data) => Some(data),
            Err(TryRecvError::Disconnected) => Some(Err("Operation was interrupted.".into())),
            Err(TryRecvError::Empty) => None,
        }
    }
    pub fn cancel(&self) {
        self.cancel.cancel()
    }
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.cancel.cancel()
    }
}
