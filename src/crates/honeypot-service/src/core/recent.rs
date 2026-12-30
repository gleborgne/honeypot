//! A small working set shared by the thread, sessions and transcript routes.
//! The index lock is never held while reading or decoding events.

use super::{Core, lock};
use honeypot_core::{EventEnvelope, ExecutionEvent};
use honeypot_store::{JournalTail, StoreError};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

type Tail = Mutex<JournalTail<ExecutionEvent>>;
type Reader = Arc<Tail>;
const JOURNALS: usize = 4;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Recent {
    retained: Mutex<VecDeque<Entry>>,
    // Concurrent thread/session requests can share one decode. No strong
    // reference to a large raw journal survives the last read.
    reading: Mutex<BTreeMap<PathBuf, Weak<Tail>>>,
}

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
        lock(&self.retained).retain(|entry| !entry.path.starts_with(path));
        lock(&self.reading).retain(|file, _| !file.starts_with(path));
    }

    pub(super) fn prune(&self, now: Instant) {
        lock(&self.retained).retain(|entry| now.duration_since(entry.used) < IDLE);
        lock(&self.reading).retain(|_, reader| reader.strong_count() > 0);
    }

    fn reader(&self, path: &Path, bytes: u64) -> Reader {
        let mut recent = lock(&self.retained);
        let at = recent.iter().position(|entry| entry.path == path);
        let cached = at.and_then(|i| recent.remove(i));
        if bytes > MAX_BYTES {
            drop(recent);
            let mut reading = lock(&self.reading);
            if let Some(reader) = reading.get(path).and_then(Weak::upgrade) {
                return reader;
            }
            reading.retain(|_, reader| reader.strong_count() > 0);
            let reader = Arc::new(Mutex::new(JournalTail::new(path.to_owned())));
            reading.insert(path.into(), Arc::downgrade(&reader));
            return reader;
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
        reader
    }
}

impl Core {
    pub(crate) fn run_events(
        &self,
        path: &Path,
    ) -> Result<Arc<Vec<EventEnvelope<ExecutionEvent>>>, StoreError> {
        let bytes = std::fs::metadata(path).map_or(0, |m| m.len());
        let reader = self.recent.reader(path, bytes);
        let result = lock(&reader).read();
        self.transcript.prune();
        result
    }
}

#[test]
fn journal_retention_is_bounded_even_at_rest() {
    let cache = Recent::default();
    let first = Arc::downgrade(&cache.reader(Path::new("one"), MAX_BYTES));
    let second = Arc::downgrade(&cache.reader(Path::new("two/log"), MAX_BYTES));
    assert!(first.upgrade().is_none());
    cache.forget(Path::new("two"));
    assert!(second.upgrade().is_none());
    let third = Arc::downgrade(&cache.reader(Path::new("three"), 1));
    cache.prune(Instant::now() + IDLE);
    assert!(third.upgrade().is_none());
}

#[test]
fn oversized_journals_are_shared_only_while_reading() {
    let cache = Recent::default();
    let path = Path::new("large");
    let first = cache.reader(path, MAX_BYTES + 1);
    let next = cache.reader(path, MAX_BYTES + 1);
    assert!(Arc::ptr_eq(&first, &next));
    let weak = Arc::downgrade(&first);
    drop((first, next));
    assert!(weak.upgrade().is_none());
}
