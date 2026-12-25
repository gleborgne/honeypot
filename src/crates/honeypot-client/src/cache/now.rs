//! A read that does not wait for the snapshot.

use super::*;

impl CachedClient {
    /// The review as the service has it now, also for the next readers. Blocks.
    pub(crate) fn read_review_now(&self, task: &TaskId) -> ClientResult<ReviewView> {
        let generation = self.shared.state().generation;
        let review = self.inner.review(task)?;
        self.shared.state().entries.insert(
            Key::Review(task.clone()),
            Entry {
                generation,
                fetched: Instant::now(),
                value: Ok(Value::Review(Box::new(review.clone()))),
            },
        );
        Ok(review)
    }
}
