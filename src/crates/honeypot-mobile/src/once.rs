//! The same key twice does the thing once. A phone that lost the answer sends its message again:
//! the second call waits for the first one, or gets its answer.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;
use tokio::sync::watch;

use crate::caller::{NOT_CONFIRMED, PARTLY_SENT};
use crate::refusal::{Answer, Refusal};

/// The finished calls remembered, all phones together. Kept in memory: a restart of the service
/// forgets them.
const KEPT: usize = 2_000;
const MAX_KEY: usize = 100;

type Outcome = Option<Answer<Value>>;

#[derive(Clone, Default)]
pub struct Once(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    calls: HashMap<Id, Call>,
    /// The finished ones, oldest first. A call at work is not here: it is never forgotten.
    finished: VecDeque<Id>,
}

struct Call {
    print: String,
    outcome: watch::Receiver<Outcome>,
}

/// The phone, its key.
type Id = (String, String);

impl Once {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Runs `work`, or gives what the same call gave. The work goes on when the phone hangs up.
    /// A refused call is forgotten: nothing was done, the phone may try again.
    ///
    /// `print`: what the call does, and with what. A key already used for something else is
    /// refused.
    ///
    /// `lasting`: the service knows the key too. A call that may have been done is then asked again.
    pub async fn run<F>(
        &self,
        device: &str,
        key: &str,
        print: &str,
        lasting: bool,
        work: F,
    ) -> Answer<Value>
    where
        F: Future<Output = Answer<Value>> + Send + 'static,
    {
        if key.trim().is_empty() || key.len() > MAX_KEY {
            return Err(Refusal::bad_request());
        }
        let id: Id = (device.to_owned(), key.to_owned());
        let mut outcome = {
            let mut state = self.state();
            match state.calls.get(&id) {
                Some(call) if call.print != print => return Err(Refusal::conflict("key_reused")),
                Some(call) => call.outcome.clone(),
                None => {
                    let (tell, outcome) = watch::channel(None);
                    let call = Call {
                        print: print.to_owned(),
                        outcome: outcome.clone(),
                    };
                    state.calls.insert(id.clone(), call);
                    let once = self.clone();
                    tokio::spawn(async move {
                        // Apart, so that a panic gives an answer too.
                        let done = tokio::spawn(work)
                            .await
                            .unwrap_or_else(|panic| Err(Refusal::internal(&panic)));
                        once.state().end(id, lasting, &done);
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
    fn end(&mut self, id: Id, lasting: bool, done: &Answer<Value>) {
        // Nobody knows how a call that was not confirmed ended, and the pictures of one that was
        // partly sent are there: the same key must not do it again.
        let nothing_done = |refusal: &Refusal| {
            lasting || ![NOT_CONFIRMED, PARTLY_SENT].contains(&refusal.code.as_str())
        };
        if done.as_ref().is_err_and(nothing_done) {
            self.calls.remove(&id);
            return;
        }
        self.finished.push_back(id);
        while self.finished.len() > KEPT {
            if let Some(oldest) = self.finished.pop_front() {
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

    use tokio::sync::oneshot;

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
            once.run("d", "k", "message", false, count(&done)),
            once.run("d", "k", "message", false, count(&done)),
        );
        assert_eq!((a, b), (Ok(Value::from(1)), Ok(Value::from(1))));
        let later = once.run("d", "k", "message", false, count(&done)).await;
        assert_eq!(later, Ok(Value::from(1)));
        let other = once
            .run("other phone", "k", "message", false, count(&done))
            .await;
        assert_eq!(other, Ok(Value::from(2)));
    }

    #[tokio::test]
    async fn a_key_belongs_to_what_it_was_used_for() {
        let (once, done) = (Once::default(), Arc::new(AtomicU32::new(0)));
        let first = once
            .run("d", "k", "chat a: hello", false, count(&done))
            .await;
        assert_eq!(first, Ok(Value::from(1)));
        for other in ["chat a: goodbye", "chat b: hello"] {
            let refused = once.run("d", "k", other, false, count(&done)).await;
            assert_eq!(refused, Err(Refusal::conflict("key_reused")), "{other}");
        }
        assert_eq!(done.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_call_at_work_is_never_forgotten() {
        let (once, done) = (Once::default(), Arc::new(AtomicU32::new(0)));
        let (go, wait) = oneshot::channel::<()>();
        let slow = tokio::spawn({
            let (once, done) = (once.clone(), done.clone());
            async move {
                let work = async move {
                    let _ = wait.await;
                    count(&done).await
                };
                once.run("d", "slow", "m", false, work).await
            }
        });
        while once.state().calls.is_empty() {
            tokio::task::yield_now().await;
        }
        for n in 0..=KEPT {
            let key = format!("k{n}");
            let quick = once
                .run("d", &key, "m", false, async { Ok(Value::Null) })
                .await;
            assert_eq!(quick, Ok(Value::Null));
        }
        assert_eq!(once.state().finished.len(), KEPT);
        let again = once.run("d", "slow", "m", false, count(&done));
        let _ = go.send(());
        assert_eq!(again.await, Ok(Value::from(1)));
        assert_eq!(slow.await.expect("ended"), Ok(Value::from(1)));
    }

    #[tokio::test]
    async fn a_phone_that_hangs_up_does_not_stop_the_work() {
        let (once, done) = (Once::default(), Arc::new(AtomicU32::new(0)));
        let call = once.run("d", "k", "message", false, count(&done));
        assert!(
            tokio::time::timeout(Duration::from_millis(1), call)
                .await
                .is_err()
        );
        let again = once.run("d", "k", "message", false, count(&done)).await;
        assert_eq!(again, Ok(Value::from(1)));
    }

    #[tokio::test]
    async fn a_refused_or_broken_call_can_be_tried_again() {
        let once = Once::default();
        let refused = once
            .run("d", "k", "m", false, async { Err(Refusal::service_down()) })
            .await;
        assert_eq!(refused, Err(Refusal::service_down()));
        let broken = once
            .run("d", "k", "m", false, async { panic!("on purpose") })
            .await;
        assert!(broken.is_err_and(|r| r.code == "internal"));
        let (calls, finished) = {
            let state = once.state();
            (state.calls.len(), state.finished.len())
        };
        assert_eq!((calls, finished), (0, 0), "a refusal leaves nothing behind");
        // With a yes this time: another body.
        let good = once
            .run("d", "k", "m confirmed", false, async { Ok(Value::Null) })
            .await;
        assert_eq!(good, Ok(Value::Null));
    }

    #[tokio::test]
    async fn a_call_that_may_have_been_done_is_not_done_again() {
        for code in [NOT_CONFIRMED, PARTLY_SENT] {
            let (once, done) = (Once::default(), Arc::new(AtomicU32::new(0)));
            let lost = Refusal::conflict(code);
            let first = lost.clone();
            let refused = once.run("d", "k", "m", false, async { Err(first) }).await;
            assert_eq!(refused, Err(lost.clone()));
            assert_eq!(
                once.run("d", "k", "m", false, count(&done)).await,
                Err(lost)
            );
            assert_eq!(done.load(Ordering::SeqCst), 0);
        }
    }

    #[tokio::test]
    async fn a_key_the_service_knows_may_ask_again() {
        for code in [NOT_CONFIRMED, PARTLY_SENT] {
            let (once, done) = (Once::default(), Arc::new(AtomicU32::new(0)));
            let lost = async move { Err(Refusal::conflict(code)) };
            assert!(once.run("d", "k", "m", true, lost).await.is_err());
            let again = once.run("d", "k", "m", true, count(&done)).await;
            assert_eq!(again, Ok(Value::from(1)));
        }
    }

    #[tokio::test]
    async fn a_key_is_needed() {
        let once = Once::default();
        for key in ["", "  ", &"k".repeat(101)] {
            let refused = once
                .run("d", key, "m", false, async { Ok(Value::Null) })
                .await;
            assert_eq!(refused, Err(Refusal::bad_request()));
        }
    }
}
