//! A small working set shared by the thread, sessions and transcript routes.
//! The index lock is never held while reading or decoding events.

use super::{Core, lock};
use honeypot_core::{EventEnvelope, ExecutionEvent};
use honeypot_store::{JournalTail, StoreError};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Reader = Arc<Mutex<JournalTail<ExecutionEvent>>>;
const JOURNALS: usize = 4;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Recent(Mutex<VecDeque<Entry>>);

struct Entry {
    path: PathBuf,
    reader: Reader,
    bytes: u64,
    used: Instant,
}

const IDLE: Duration = Duration::from_secs(120);
const TOTAL_BYTES: u64 = 12 * 1024 * 1024;

impl Recent {
    pub(super) fn forget(&self, path: &Path) {
        lock(&self.0).retain(|entry| !entry.path.starts_with(path));
    }

    pub(super) fn prune(&self, now: Instant) {
        lock(&self.0).retain(|entry| now.duration_since(entry.used) < IDLE);
    }

    fn reader(&self, path: &Path, bytes: u64) -> Option<Reader> {
        let mut recent = lock(&self.0);
        let at = recent.iter().position(|entry| entry.path == path);
        let cached = at.and_then(|i| recent.remove(i));
        if bytes > MAX_BYTES {
            return None;
        }
        let reader = cached
            .map(|entry| entry.reader)
            .unwrap_or_else(|| Arc::new(Mutex::new(JournalTail::new(path.to_owned()))));
        recent.push_front(Entry {
            path: path.to_owned(),
            bytes,
            reader: reader.clone(),
            used: Instant::now(),
        });
        let mut total = 0;
        let keep = recent
            .iter()
            .take(JOURNALS)
            .take_while(|entry| {
                total += entry.bytes;
                total <= TOTAL_BYTES
            })
            .count();
        recent.truncate(keep);
        Some(reader)
    }
}

impl Core {
    pub(crate) fn run_events(
        &self,
        path: &Path,
    ) -> Result<Arc<Vec<EventEnvelope<ExecutionEvent>>>, StoreError> {
        let bytes = std::fs::metadata(path).map_or(0, |m| m.len());
        let Some(reader) = self.recent.reader(path, bytes) else {
            return honeypot_store::read_from(path, 1).map(Arc::new);
        };
        let result = lock(&reader).read();
        self.transcript.prune();
        result
    }
}

#[test]
fn journal_retention_is_bounded_even_at_rest() {
    let cache = Recent::default();
    let first = Arc::downgrade(&cache.reader(Path::new("one"), MAX_BYTES).unwrap());
    let second = Arc::downgrade(&cache.reader(Path::new("two/log"), MAX_BYTES).unwrap());
    assert!(first.upgrade().is_none());
    cache.forget(Path::new("two"));
    assert!(second.upgrade().is_none());
    let third = Arc::downgrade(&cache.reader(Path::new("three"), 1).unwrap());
    cache.prune(Instant::now() + IDLE);
    assert!(third.upgrade().is_none());
}
