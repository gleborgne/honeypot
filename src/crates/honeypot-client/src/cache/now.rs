//! The reads that do not wait for the snapshot.

use super::*;

/// How long a message that went through waits for the conversation that shows it.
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

    /// A message went through. What shows it is read again before this returns, so that a screen
    /// can empty its field and show the message at the same moment. A slow read is not waited for:
    /// the message is sent, whatever becomes of it.
    pub(crate) fn wrote_message<T>(
        &self,
        result: ClientResult<T>,
        shown_in: impl FnOnce(&T) -> Vec<Key>,
    ) -> ClientResult<T> {
        let answer = result?;
        self.shared.invalidate();
        let known: Vec<Key> = {
            let state = self.shared.state();
            let mut keys = shown_in(&answer);
            for key in shown_in_recent(&state, &keys) {
                keys.push(key);
            }
            // What no screen has read is not on screen.
            keys.into_iter()
                .filter(|key| state.entries.contains_key(key))
                .collect()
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
        self.shared.broadcast(ServiceEvent::Changed);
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
