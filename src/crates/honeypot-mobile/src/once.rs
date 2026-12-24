//! The same key twice does the thing once. A phone that lost the answer sends its message again:
//! the second call waits for the first one, or gets its answer.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;
use tokio::sync::watch;

use crate::caller::NOT_CONFIRMED;
use crate::refusal::{Answer, Refusal};

/// The answers kept, all phones together. Kept in memory: a restart of the service forgets them.
const KEPT: usize = 2_000;
const MAX_KEY: usize = 100;

type Outcome = Option<Answer<Value>>;

#[derive(Clone, Default)]
pub struct Once(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    calls: HashMap<Id, watch::Receiver<Outcome>>,
    order: VecDeque<Id>,
}

/// The phone, what it does, its key.
type Id = (String, String, String);

impl Once {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Runs `work`, or gives what the same call gave. The work goes on when the phone hangs up.
    /// A refused call is forgotten: nothing was done, the phone may try again.
    pub async fn run<F>(&self, device: &str, what: &str, key: &str, work: F) -> Answer<Value>
    where
        F: Future<Output = Answer<Value>> + Send + 'static,
    {
        if key.trim().is_empty() || key.len() > MAX_KEY {
            return Err(Refusal::bad_request());
        }
        let id: Id = (device.to_owned(), what.to_owned(), key.to_owned());
        let mut outcome = {
            let mut state = self.state();
            match state.calls.get(&id) {
                Some(outcome) => outcome.clone(),
                None => {
                    let (tell, outcome) = watch::channel(None);
                    state.keep(id.clone(), outcome.clone());
                    let once = self.clone();
                    tokio::spawn(async move {
                        // Apart, so that a panic gives an answer too.
                        let done = tokio::spawn(work)
                            .await
                            .unwrap_or_else(|panic| Err(Refusal::internal(&panic)));
                        // Nobody knows how that one ended: the same key must not do it again.
                        let known = |refusal: &Refusal| refusal.code != NOT_CONFIRMED;
                        if done.as_ref().is_err_and(known) {
                            once.state().calls.remove(&id);
                        }
                        let _ = tell.send(Some(done));
                    });
                    outcome
                }
            }
        };
        let done = outcome.wait_for(Option::is_some).await;
        match done.as_deref() {
            Ok(Some(answer)) => answer.clone(),
            _ => Err(Refusal::internal(&"a call ended without an answer")),
        }
    }
}

impl State {
    fn keep(&mut self, id: Id, outcome: watch::Receiver<Outcome>) {
        self.order.push_back(id.clone());
        self.calls.insert(id, outcome);
        while self.order.len() > KEPT {
            if let Some(oldest) = self.order.pop_front() {
                self.calls.remove(&oldest);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    fn count(done: &Arc<AtomicU32>) -> impl Future<Output = Answer<Value>> + Send + use<> {
        let done = done.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            Ok(Value::from(done.fetch_add(1, Ordering::SeqCst) + 1))
        }
    }

    #[tokio::test]
    async fn the_same_key_does_it_once_even_at_the_same_time() {
        let (once, done) = (Once::default(), Arc::new(AtomicU32::new(0)));
        let (a, b) = tokio::join!(
            once.run("d", "message", "k", count(&done)),
            once.run("d", "message", "k", count(&done)),
        );
        assert_eq!((a, b), (Ok(Value::from(1)), Ok(Value::from(1))));
        let later = once.run("d", "message", "k", count(&done)).await;
        assert_eq!(later, Ok(Value::from(1)));
        let other = once.run("other phone", "message", "k", count(&done)).await;
        assert_eq!(other, Ok(Value::from(2)));
    }

    #[tokio::test]
    async fn a_phone_that_hangs_up_does_not_stop_the_work() {
        let (once, done) = (Once::default(), Arc::new(AtomicU32::new(0)));
        let call = once.run("d", "message", "k", count(&done));
        assert!(
            tokio::time::timeout(Duration::from_millis(1), call)
                .await
                .is_err()
        );
        let again = once.run("d", "message", "k", count(&done)).await;
        assert_eq!(again, Ok(Value::from(1)));
    }

    #[tokio::test]
    async fn a_refused_or_broken_call_can_be_tried_again() {
        let once = Once::default();
        let refused = once
            .run("d", "m", "k", async { Err(Refusal::service_down()) })
            .await;
        assert_eq!(refused, Err(Refusal::service_down()));
        let broken = once
            .run("d", "m", "k", async { panic!("on purpose") })
            .await;
        assert!(broken.is_err_and(|r| r.code == "internal"));
        let good = once.run("d", "m", "k", async { Ok(Value::Null) }).await;
        assert_eq!(good, Ok(Value::Null));
    }

    #[tokio::test]
    async fn a_call_that_may_have_been_done_is_not_done_again() {
        let (once, done) = (Once::default(), Arc::new(AtomicU32::new(0)));
        let lost = Refusal::conflict(NOT_CONFIRMED);
        let first = lost.clone();
        let refused = once.run("d", "m", "k", async { Err(first) }).await;
        assert_eq!(refused, Err(lost.clone()));
        assert_eq!(once.run("d", "m", "k", count(&done)).await, Err(lost));
        assert_eq!(done.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_key_is_needed() {
        let once = Once::default();
        for key in ["", "  ", &"k".repeat(101)] {
            let refused = once.run("d", "m", key, async { Ok(Value::Null) }).await;
            assert_eq!(refused, Err(Refusal::bad_request()));
        }
    }
}
