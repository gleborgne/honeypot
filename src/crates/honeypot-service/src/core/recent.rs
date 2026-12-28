//! A small working set shared by the thread, sessions and transcript routes.
//! The index lock is never held while reading or decoding events.

use super::{Core, lock};
use honeypot_core::{EventEnvelope, ExecutionEvent};
use honeypot_store::{JournalTail, StoreError};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Reader = Arc<Mutex<JournalTail<ExecutionEvent>>>;
const JOURNALS: usize = 4;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Recent(Mutex<VecDeque<(PathBuf, Reader)>>);

impl Core {
    pub(crate) fn run_events(
        &self,
        path: &Path,
    ) -> Result<Arc<Vec<EventEnvelope<ExecutionEvent>>>, StoreError> {
        let large = std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES);
        let reader = {
            let mut recent = lock(&self.recent.0);
            let at = recent.iter().position(|(key, _)| key == path);
            let cached = at.and_then(|i| recent.remove(i));
            if large {
                drop(recent);
                return honeypot_store::read_from(path, 1).map(Arc::new);
            }
            let entry = cached.unwrap_or_else(|| {
                (
                    path.to_owned(),
                    Arc::new(Mutex::new(JournalTail::new(path.to_owned()))),
                )
            });
            let reader = Arc::clone(&entry.1);
            recent.push_front(entry);
            recent.truncate(JOURNALS);
            reader
        };
        lock(&reader).read()
    }
}
