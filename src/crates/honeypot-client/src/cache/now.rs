//! A read that does not wait for the snapshot.

use super::*;

impl CachedClient {
    /// The review as the service has it now, also for the next readers. Blocks.
    pub(crate) fn read_review_now(&self, task: &TaskId) -> ClientResult<ReviewView> {
        let key = Key::Review(task.clone());
        let (generation, asked) = {
            let mut state = self.shared.state();
            (state.generation, state.asks())
        };
        let review = self.inner.review_now(task)?;
        let mut state = self.shared.state();
        // A read that started later knows more than this one, even when it ended before.
        if state.knows_newer(&key, asked) {
            return match state.entries.get(&key).map(|entry| entry.value.as_ref()) {
                Some(Ok(Value::Review(newer))) => Ok(newer.as_ref().clone()),
                _ => Ok(review),
            };
        }
        let entry = Entry {
            generation,
            asked,
            used: Instant::now(),
            fetched: Instant::now(),
            value: Arc::new(Ok(Value::Review(Box::new(review.clone())))),
        };
        state.entries.insert(key, entry);
        let evicted = state.trim_details();
        drop(state);
        drop(evicted);
        Ok(review)
    }
}
