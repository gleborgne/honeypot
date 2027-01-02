//! The threads that read from the service, and what the snapshot keeps of what they bring.

use super::results::{ResultsKey, ResultsValue};
use super::*;

/// How much text the past versions of documents may hold together. A document rewritten all day
/// has hundreds of them, and only the last ones opened are looked at again.
pub(super) const OLD_VERSIONS: usize = 16 * 1024 * 1024;
/// A value no screen asked for since then is not read again before somebody does.
const WANTED: Duration = Duration::from_secs(5);

impl State {
    /// The number of a read that starts now.
    pub(super) fn asks(&mut self) -> u64 {
        self.asked += 1;
        self.asked
    }

    /// What a thread of this lane reads now.
    pub(super) fn next(&mut self, lane: Lane) -> Option<Key> {
        let at = self.queue.iter().position(|key| lane.takes(key))?;
        self.queue.remove(at)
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

    /// The same, before what waits already.
    pub(super) fn read_first(&mut self, key: Key) {
        let waits = self.queue.contains(&key);
        self.queue.retain(|other| *other != key);
        if self.queued.insert(key.clone()) || waits {
            self.queue.push_front(key);
        } else {
            self.written.insert(key);
        }
    }

    /// Keep a working set of detail screens. Global and offline board snapshots
    /// stay available, and a pending refresh must retain its ordering information.
    pub(super) fn trim_details(&mut self) -> Option<Entry> {
        const LIMIT: usize = 96;
        self.trim_pending = false;
        if self.entries.len() <= LIMIT {
            return None;
        }
        let details = self.entries.iter().filter(|(key, _)| {
            matches!(
                key,
                Key::Execution(_)
                    | Key::ExecutionRecord(_)
                    | Key::Log(_)
                    | Key::Diff(_)
                    | Key::Review(_)
                    | Key::Chat(_)
                    | Key::Sessions(_)
                    | Key::Transcript(..)
                    | Key::Recent(..)
                    | Key::TaskInfo(_)
                    | Key::ExecutionById(..)
                    | Key::LaunchPreview(_)
                    | Key::Code(_)
                    | Key::CodeHere(_)
                    | Key::TaskAttachments(..)
                    | Key::Logbook(_)
                    | Key::BoardTask(_)
                    | Key::Thread(_)
                    | Key::TaskAgents(_)
                    | Key::Documents(_)
                    | Key::Document(..)
                    | Key::Notes(_)
                    | Key::Results(_)
                    | Key::Points(_)
                    | Key::AgentReview(_)
                    | Key::Team(_)
                    | Key::Places(_)
                    | Key::Folder(..)
                    | Key::FoundFiles(..)
                    | Key::File(..)
                    | Key::FileDiff(..)
            )
        });
        details.clone().nth(LIMIT)?;
        // A screen can need more entries than the budget. Let the current
        // burst finish before evicting any of its visible files.
        self.trim_pending = true;
        let oldest = details
            .filter(|(key, entry)| {
                !self.queued.contains(*key) && entry.used.elapsed() >= Duration::from_secs(2)
            })
            .min_by_key(|(_, entry)| entry.used)?
            .0
            .clone();
        self.entries.remove(&oldest)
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
    /// The reads of the lists share the open tasks until one of them changes.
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

pub(super) fn work(shared: &Shared, client: &dyn ServiceClient, lane: Lane) {
    loop {
        let (key, generation, lists, asked, queued) = {
            let mut state = shared.state();
            loop {
                if state.stop {
                    return;
                }
                if let Some(key) = state.next(lane) {
                    let asked = state.asks();
                    let queued = state.timed.remove(&key);
                    break (key, state.generation, state.lists, asked, queued);
                }
                if state.trim_pending {
                    let (guard, timed) = shared
                        .work
                        .wait_timeout(state, Duration::from_secs(2))
                        .unwrap_or_else(|p| p.into_inner());
                    state = guard;
                    if timed.timed_out() {
                        while let Some(old) = state.trim_details() {
                            drop(state);
                            drop(old);
                            state = shared.state();
                        }
                    }
                } else {
                    state = shared.work.wait(state).unwrap_or_else(|p| p.into_inner());
                }
            }
        };
        let start = Instant::now();
        let batch = matches!(key, Key::Projects | Key::Counters | Key::Kanban)
            .then(|| shared.board_reads(lists));
        let value = Arc::new(fetch(
            client,
            &key,
            batch.as_deref().unwrap_or(&BoardReads::default()),
        ));
        if let (Some((id, queued)), Key::Recent(run, agent, limit)) = (queued, &key) {
            eprintln!(
                "thread_read opening={id} run={run} agent={agent} limit={limit} queue_us={} fetch_us={}",
                start.duration_since(queued).as_micros(),
                start.elapsed().as_micros()
            );
        }
        // Preserve the Arc used by the desktop when polling an unchanged suffix.
        // Compare outside the lock, before making the refreshed entry visible.
        let value = if matches!(key, Key::Recent(..)) {
            let old = shared.state().entries.get(&key).map(|e| e.value.clone());
            old.filter(|old| *old == value).unwrap_or(value)
        } else {
            value
        };
        let (previous, evicted, smaller, again) = {
            let mut state = shared.state();
            if state.written.remove(&key) {
                state.queue.push_back(key);
                shared.work.notify_all();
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
                    old.stale = false;
                }
                continue;
            }
            let version = matches!(key, Key::Results(ResultsKey::DocumentAt(..)));
            // Larger suffixes replace their predecessors. Never release a large
            // transcript under the lock or evict an in-flight read.
            let mut smaller = Vec::new();
            if let Key::Recent(run, agent, limit) = &key
                && value.is_ok()
            {
                let old: Vec<_> = state
                    .entries
                    .keys()
                    .filter(|k| {
                        matches!(k, Key::Recent(r,a,n) if r==run && a==agent && n<limit)
                            && !state.queued.contains(*k)
                    })
                    .cloned()
                    .collect();
                smaller.extend(old.iter().filter_map(|k| state.entries.remove(k)));
            }
            // Something happened while it was read: what came may be from before. It is shown, and
            // read once more, or nobody would ask for it again.
            let stale = state.touched_since(&key, asked);
            let old = generation < state.generation;
            let wanted = state
                .entries
                .get(&key)
                .is_none_or(|e| e.used.elapsed() < WANTED);
            let again = (stale || old) && wanted && !matches!(key, Key::Places(_));
            if again && state.queued.insert(key.clone()) {
                state.queue.push_back(key.clone());
            }
            let previous = state.entries.insert(
                key,
                Entry {
                    generation,
                    stale,
                    asked,
                    used: Instant::now(),
                    fetched: Instant::now(),
                    value: Arc::clone(&value),
                },
            );
            if version {
                state.forget_old_versions();
            }
            (previous, state.trim_details(), smaller, again)
        };
        drop((evicted, smaller));
        if again {
            shared.work.notify_all();
        }
        // Compare and release the old snapshot outside the cache lock.
        if previous.is_none_or(|old| old.value != value) {
            shared.broadcast(ServiceEvent::Ready);
        }
    }
}
