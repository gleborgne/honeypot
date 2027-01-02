//! The reads that do not wait for the snapshot.

use super::*;

/// How long a write waits for the value that shows it.
const SHOWN_WITHIN: Duration = Duration::from_secs(2);

impl CachedClient {
    /// The review as the service has it now, also for the next readers. Blocks.
    pub(crate) fn read_review_now(&self, task: &TaskId) -> ClientResult<ReviewView> {
        let key = Key::Review(task.clone());
        let (generation, asked) = self.shared.starts_reading();
        let review = self.inner.review_now(task)?;
        let value = Value::Review(Box::new(review.clone()));
        match self.shared.keep(key, generation, asked, value).as_ref() {
            Ok(Value::Review(known)) => Ok(known.as_ref().clone()),
            _ => Ok(review),
        }
    }

    /// A message went through. Only what it touches is out of date, and what shows it is read
    /// before the rest. It does not wait for that: the screen shows the message already.
    pub(crate) fn wrote_message<T>(
        &self,
        result: ClientResult<T>,
        touched: impl FnOnce(&T) -> Change,
        shown_in: impl FnOnce(&T) -> Vec<Key>,
    ) -> ClientResult<T> {
        let answer = result?;
        let change = touched(&answer);
        {
            let mut state = self.shared.state();
            state.touch(change.clone());
            for key in on_screen(&state, shown_in(&answer)) {
                state.read_first(key);
            }
        }
        self.shared.work.notify_all();
        self.shared.broadcast(ServiceEvent::Touched(change));
        Ok(answer)
    }

    /// A write, and the value that shows it: it is read again before this returns, so that the
    /// screen never draws the one from before. A slow read is not waited for.
    pub(crate) fn wrote_shown<T>(
        &self,
        result: ClientResult<T>,
        change: Change,
        key: Key,
    ) -> ClientResult<T> {
        let answer = result?;
        let known = {
            let mut state = self.shared.state();
            state.touch(change.clone());
            on_screen(&state, vec![key])
        };
        let (done, reads) = channel();
        for key in known {
            let (shared, inner) = (Arc::clone(&self.shared), Arc::clone(&self.inner));
            let done = done.clone();
            thread::spawn(move || {
                let (generation, asked) = shared.starts_reading();
                if let Ok(value) = fetch(inner.as_ref(), &key, &BoardReads::default()) {
                    shared.keep(key, generation, asked, value);
                }
                let _ = done.send(());
            });
        }
        drop(done);
        let limit = Instant::now() + SHOWN_WITHIN;
        while reads
            .recv_timeout(limit.saturating_duration_since(Instant::now()))
            .is_ok()
        {}
        self.shared.broadcast(ServiceEvent::Touched(change));
        Ok(answer)
    }
}

impl Shared {
    fn starts_reading(&self) -> (u64, u64) {
        let mut state = self.state();
        (state.generation, state.asks())
    }

    /// Keeps what a read brought, and answers what is known now: a read that started later knows
    /// more than this one, even when it ended before.
    fn keep(
        &self,
        key: Key,
        generation: u64,
        asked: u64,
        value: Value,
    ) -> Arc<ClientResult<Value>> {
        let mut state = self.state();
        if state.knows_newer(&key, asked)
            && let Some(entry) = state.entries.get(&key)
        {
            return Arc::clone(&entry.value);
        }
        let value = Arc::new(Ok(value));
        let entry = Entry {
            generation,
            stale: state.touched_since(&key, asked),
            asked,
            used: Instant::now(),
            fetched: Instant::now(),
            value: Arc::clone(&value),
        };
        let previous = state.entries.insert(key, entry);
        let evicted = state.trim_details();
        drop(state);
        drop((previous, evicted));
        value
    }
}

/// These values and the recent part of the same conversations, without those no screen has read.
fn on_screen(state: &State, mut keys: Vec<Key>) -> Vec<Key> {
    keys.extend(shown_in_recent(state, &keys));
    keys.retain(|key| state.entries.contains_key(key));
    keys
}

/// Refresh the most recently viewed suffix alongside any full cockpit transcript.
fn shown_in_recent(state: &State, keys: &[Key]) -> Vec<Key> {
    keys.iter()
        .filter_map(|key| {
            let Key::Transcript(run, agent) = key else {
                return None;
            };
            state
                .entries
                .iter()
                .filter(|(k, _)| matches!(k,Key::Recent(r,a,_) if r==run && a==agent))
                .max_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone())
        })
        .collect()
}
