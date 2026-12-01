//! Watches the root folder and reloads the catalog when a file changes (spec §4).
//!
//! Executions already started keep their frozen configuration: only what starts
//! afterwards sees the new catalog.

use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Weak};
use std::time::Duration;

use notify::{RecursiveMode, Watcher};

use crate::core::{Core, lock};

/// Quiet time after the last change before reloading (editors write in bursts).
const DEBOUNCE: Duration = Duration::from_millis(300);

pub fn watch_root(core: &Arc<Core>) -> notify::Result<()> {
    let (tx, rx) = channel::<()>();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && !event.kind.is_access()
        {
            let _ = tx.send(());
        }
    })?;
    watcher.watch(&core.root, RecursiveMode::Recursive)?;
    *lock(&core.watcher) = Some(watcher);

    let weak: Weak<Core> = Arc::downgrade(core);
    std::thread::Builder::new()
        .name("honeypot-root-watch".into())
        .spawn(move || {
            // The loop ends when the watcher (and its sender) is dropped with the core.
            while rx.recv().is_ok() {
                loop {
                    match rx.recv_timeout(DEBOUNCE) {
                        Ok(()) => continue,
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                let Some(core) = weak.upgrade() else { return };
                let catalog = core.reload_catalog();
                tracing::info!(
                    agents = catalog.agents.len(),
                    orchestrations = catalog.orchestrations.len(),
                    errors = catalog.has_errors(),
                    "root folder reloaded"
                );
            }
        })
        .map(|_| ())
        .map_err(notify::Error::io)
}
