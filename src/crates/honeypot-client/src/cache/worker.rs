//! The threads that read from the service, and what the snapshot keeps of what they bring.

use super::results::{ResultsKey, ResultsValue};
use super::*;

/// How much text the past versions of documents may hold together. A document rewritten all day
/// has hundreds of them, and only the last ones opened are looked at again.
pub(super) const OLD_VERSIONS: usize = 16 * 1024 * 1024;

impl State {
    /// The number of a read that starts now.
    pub(super) fn asks(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// Whether what is known comes from a read that started after this one.
    pub(super) fn knows_newer(&self, key: &Key, asked: u64) -> bool {
        self.entries.get(key).is_some_and(|e| e.asked > asked)
    }

    /// Reads a value again after a write, even when a worker is reading it right now.
    pub(super) fn read_again(&mut self, key: Key) {
        if self.queued.insert(key.clone()) {
            self.queue.push_back(key);
        } else if !self.queue.contains(&key) {
            self.written.insert(key);
        }
    }

    /// Lets the past versions read first go, once they are too many.
    pub(super) fn forget_old_versions(&mut self) {
        let versions = self.entries.iter().filter_map(|(key, entry)| {
            let Key::Results(ResultsKey::DocumentAt(..)) = key else {
                return None;
            };
            let size = match entry.value.as_ref() {
                Ok(Value::Results(ResultsValue::DocumentAt(document))) => document.text.len(),
                _ => 0,
            };
            Some((entry.fetched, size, key))
        });
        let mut versions: Vec<_> = versions.collect();
        let mut total: usize = versions.iter().map(|(_, size, _)| size).sum();
        if total <= OLD_VERSIONS {
            return;
        }
        versions.sort_by_key(|(fetched, ..)| *fetched);
        // The one that just came stays, however long it is.
        versions.pop();
        let gone = versions.into_iter().take_while(|(_, size, _)| {
            let over = total > OLD_VERSIONS;
            total -= size;
            over
        });
        let gone: Vec<Key> = gone.map(|(.., key)| key.clone()).collect();
        for key in gone {
            self.entries.remove(&key);
        }
    }
}

impl Shared {
    pub(super) fn board_reads(&self, generation: u64) -> Arc<BoardReads> {
        let mut slot = self.board_reads.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((known, started, batch)) = &*slot {
            if *known == generation && started.elapsed() < Duration::from_secs(1) {
                return Arc::clone(batch);
            }
            // A worker from a previous generation may have been descheduled.
            if *known > generation {
                return Arc::default();
            }
        }
        let batch = Arc::default();
        *slot = Some((generation, Instant::now(), Arc::clone(&batch)));
        batch
    }
}

pub(super) fn work(shared: &Shared, client: &dyn ServiceClient) {
    loop {
        let (key, generation, asked) = {
            let mut state = shared.state();
            loop {
                if state.stop {
                    return;
                }
                if let Some(key) = state.queue.pop_front() {
                    let asked = state.asks();
                    break (key, state.generation, asked);
                }
                state = shared.work.wait(state).unwrap_or_else(|p| p.into_inner());
            }
        };
        let batch = matches!(key, Key::Projects | Key::Counters | Key::Kanban)
            .then(|| shared.board_reads(generation));
        let value = Arc::new(fetch(
            client,
            &key,
            batch.as_deref().unwrap_or(&BoardReads::default()),
        ));
        let previous = {
            let mut state = shared.state();
            if state.written.remove(&key) {
                state.queue.push_back(key);
                shared.work.notify_one();
                continue;
            }
            state.queued.remove(&key);
            if state.knows_newer(&key, asked) {
                continue;
            }
            let away = matches!(value.as_ref(), Err(ClientError::Unavailable(_)));
            let silent = away || matches!(value.as_ref(), Err(ClientError::Unauthorized));
            // The last visit known says what is new, with or without the service.
            let keeps = shared.keeps || key == Key::Visit;
            let was_read = state.entries.get(&key).is_some_and(|e| e.value.is_ok());
            if keeps && silent || away && was_read {
                if let Some(old) = state.entries.get_mut(&key) {
                    old.fetched = Instant::now();
                    old.generation = generation;
                }
                continue;
            }
            let version = matches!(key, Key::Results(ResultsKey::DocumentAt(..)));
            let previous = state.entries.insert(
                key,
                Entry {
                    generation,
                    asked,
                    fetched: Instant::now(),
                    value: Arc::clone(&value),
                },
            );
            if version {
                state.forget_old_versions();
            }
            previous
        };
        // Compare and release the old snapshot outside the cache lock.
        if previous.is_none_or(|old| old.value != value) {
            shared.broadcast(ServiceEvent::Changed);
        }
    }
}
