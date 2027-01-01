//! The live updates: "something changed, read the screen again". Never what changed: the phone
//! reads it through the routes, which check it.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use honeypot_api::changes::Topic;
use honeypot_client::ServiceEvent;
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;

use crate::connections::closed;
use crate::dto::LiveMessage;
use crate::gateway::{CLOSING, Gateway, Inner};

pub(crate) const BUFFER: usize = 64;
/// The phone takes a minute of silence for a dead connection.
const PING: Duration = Duration::from_secs(25);
/// One gesture writes several lines: one message for all of them.
const GATHER: Duration = Duration::from_millis(40);
/// The least time between two messages: agents at work change something all the time, and a phone
/// reads its whole screen again each time. The first one after a pause leaves at once.
const APART: Duration = Duration::from_millis(500);
/// The same for a phone that follows every task.
const BOARD_APART: Duration = Duration::from_millis(1_500);
/// A screen is read and its changes are followed by two requests, in any order: what changed this
/// long before the second one came may be missing from the first.
const BETWEEN: Duration = Duration::from_secs(5);
/// How often the thread checks that the gateway is still there.
const LOOK: Duration = Duration::from_secs(1);
/// A phone that takes nothing for this long is gone.
const SEND: Duration = Duration::from_secs(10);

const GOODBYE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Signal {
    Changed(Scope),
    /// The id of a phone.
    Revoked(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Scope {
    /// Every screen: nobody knows better.
    all: bool,
    tasks: Vec<String>,
}

impl Scope {
    fn all() -> Self {
        Self {
            all: true,
            tasks: Vec::new(),
        }
    }

    /// Whether a phone that shows this task, or the others (`None`), reads again.
    fn concerns(&self, task: Option<&String>) -> bool {
        self.all || task.is_none_or(|id| self.tasks.contains(id))
    }
}

/// The last signals, for a phone that starts to follow a task ([`BETWEEN`]).
#[derive(Default)]
pub(crate) struct Lately(Mutex<VecDeque<(Instant, Scope)>>);

impl Lately {
    fn add(&self, scope: Scope) {
        let mut last = self.0.lock().unwrap_or_else(|p| p.into_inner());
        last.retain(|(at, _)| at.elapsed() < BETWEEN);
        last.push_back((Instant::now(), scope));
    }

    fn concerns(&self, task: Option<&String>) -> bool {
        let last = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let mut recent = last.iter().filter(|(at, _)| at.elapsed() < BETWEEN);
        recent.any(|(_, scope)| scope.concerns(task))
    }
}

/// What the page says: the task it shows now, if it shows one.
#[derive(Deserialize)]
struct Watch {
    watch: Option<String>,
}

/// Follows the events of the service on a thread of its own, for as long as the gateway lives.
pub(crate) fn follow(gateway: &Arc<Inner>) {
    let gateway = Arc::downgrade(gateway);
    let started = std::thread::Builder::new()
        .name("phone-events".into())
        .spawn(move || {
            loop {
                let Some(events) =
                    (gateway.upgrade()).and_then(|gateway| Some(gateway.client()?.subscribe()))
                else {
                    return;
                };
                let mut told = None;
                while let Some(change) = next(&events, told) {
                    let Some(gateway) = gateway.upgrade() else {
                        return;
                    };
                    if let Some(changed) = change {
                        told = Some(Instant::now());
                        if let Signal::Changed(scope) = &changed {
                            gateway.lately.add(scope.clone());
                        }
                        let _ = gateway.live.send(changed);
                    }
                }
                std::thread::sleep(LOOK);
            }
        });
    if let Err(error) = started {
        tracing::error!(%error, "the phones get no live update");
    }
}

/// Never lose a global change in a burst.
fn batch(events: impl Iterator<Item = ServiceEvent>) -> Signal {
    let mut scope = Scope::default();
    for event in events {
        let ServiceEvent::Touched(change) = event else {
            return Signal::Changed(Scope::all());
        };
        let Some(id) = &change.task else {
            // The page of a task tells it was opened: reading it again for that would be for
            // nothing. Any other change without a task may concern it.
            if change.topics == [Topic::Visit] {
                continue;
            }
            return Signal::Changed(Scope::all());
        };
        if scope.tasks.iter().any(|known| known == id.as_str()) {
            continue;
        }
        if scope.tasks.len() == BUFFER {
            return Signal::Changed(Scope::all());
        }
        scope.tasks.push(id.to_string());
    }
    Signal::Changed(scope)
}

fn next(events: &Receiver<ServiceEvent>, told: Option<Instant>) -> Option<Option<Signal>> {
    match events.recv_timeout(LOOK) {
        Ok(ServiceEvent::Log { .. } | ServiceEvent::Disconnected(_))
        | Err(RecvTimeoutError::Timeout) => Some(None),
        Err(RecvTimeoutError::Disconnected) => None,
        Ok(first) => {
            let rest = told.map_or(Duration::ZERO, |told| APART.saturating_sub(told.elapsed()));
            std::thread::sleep(rest.max(GATHER));
            let mut pending = events.try_iter();
            let signal = batch(std::iter::once(first).chain(&mut pending));
            // An early return from batch means that all views will be refreshed.
            pending.for_each(drop);
            Some(Some(signal))
        }
    }
}

/// One phone that listens, until it leaves, is revoked, or its door closes. A phone that takes
/// nothing does not hold a door that closes.
pub(crate) async fn stream(
    socket: WebSocket,
    gateway: Gateway,
    device: String,
    task: Option<String>,
    closing: watch::Receiver<bool>,
) {
    let mut end = closing.clone();
    tokio::select! {
        () = listen(socket, gateway, device, task, closing) => {}
        () = async {
            closed(&mut end).await;
            tokio::time::sleep(CLOSING).await;
        } => {}
    }
}

async fn listen(
    mut socket: WebSocket,
    gateway: Gateway,
    device: String,
    mut task: Option<String>,
    mut closing: watch::Receiver<bool>,
) {
    let _listens = gateway.0.push.listens(&device);
    let mut revision = 0u32;
    let mut signals = gateway.0.live.subscribe();
    // When the phone is told that something changed: a phone that follows every task waits a bit.
    let mut due = gateway
        .0
        .lately
        .concerns(task.as_ref())
        .then(tokio::time::Instant::now);
    let mut told: Option<tokio::time::Instant> = None;
    // The phone was checked before the subscription: a revocation in between was not heard.
    let mut known = gateway.0.devices.contains(&device);
    let mut ping = tokio::time::interval(PING);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    while known {
        let message = tokio::select! {
            signal = signals.recv() => match signal {
                Ok(Signal::Changed(scope)) => {
                    if scope.concerns(task.as_ref()) {
                        let now = tokio::time::Instant::now();
                        let rest = told.filter(|_| task.is_none()).map(|told| told + BOARD_APART);
                        due.get_or_insert(rest.map_or(now, |rest| rest.max(now)));
                    }
                    continue;
                },
                Ok(Signal::Revoked(id)) if id == device => {
                    known = false;
                    continue;
                }
                Ok(Signal::Revoked(_)) => continue,
                // Some were missed, a revocation maybe.
                Err(RecvError::Lagged(_)) => {
                    known = gateway.0.devices.contains(&device);
                    LiveMessage::Changed
                }
                Err(RecvError::Closed) => return,
            },
            () = tokio::time::sleep_until(due.unwrap_or_else(tokio::time::Instant::now)),
                if due.is_some() =>
            {
                due = None;
                told = Some(tokio::time::Instant::now());
                if task.is_some() {
                    revision = revision.wrapping_add(1);
                    LiveMessage::Revision { revision }
                } else {
                    LiveMessage::Changed
                }
            }
            _ = ping.tick() => LiveMessage::Ping,
            heard = socket.recv() => match heard {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(Message::Text(text))) => {
                    if let Ok(now) = serde_json::from_str::<Watch>(&text) {
                        task = now.watch;
                        due = (gateway.0.lately.concerns(task.as_ref()))
                            .then(tokio::time::Instant::now);
                    }
                    continue;
                }
                Some(Ok(_)) => continue,
            },
            () = closed(&mut closing) => return close(socket).await,
        };
        if !say(&mut socket, &message).await {
            return;
        }
    }
    say(&mut socket, &LiveMessage::Revoked).await;
    close(socket).await;
}

/// Says goodbye and waits a moment for the phone to say it too: a connection cut with something
/// left to read loses the last words sent.
async fn close(mut socket: WebSocket) {
    let _ = tokio::time::timeout(GOODBYE, async {
        if socket.send(Message::Close(None)).await.is_ok() {
            while let Some(Ok(_)) = socket.recv().await {}
        }
    })
    .await;
}

async fn say(socket: &mut WebSocket, message: &LiveMessage) -> bool {
    let Ok(text) = serde_json::to_string(message) else {
        return false;
    };
    let sent = tokio::time::timeout(SEND, socket.send(Message::Text(text.into()))).await;
    matches!(sent, Ok(Ok(())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_api::changes::Change;

    fn changed(event: ServiceEvent) -> Scope {
        let Signal::Changed(scope) = batch([event].into_iter()) else {
            panic!("it is a change")
        };
        scope
    }

    #[test]
    fn unrelated_work_does_not_refresh_a_task_but_global_changes_still_do() {
        let (a, b) = (String::from("a"), String::from("b"));
        let talk = || ServiceEvent::Touched(Change::in_task("b".into(), &[Topic::Talk]));
        let Signal::Changed(scope) = batch((0..40).map(|_| talk())) else {
            panic!()
        };
        assert!(!scope.concerns(Some(&a)));
        assert!(scope.concerns(None) && scope.concerns(Some(&b)));
        let burst = batch([talk(), ServiceEvent::Changed].into_iter());
        assert_eq!(burst, Signal::Changed(Scope::all()));
    }

    #[test]
    fn a_page_that_says_it_was_opened_is_not_read_again() {
        let a = String::from("a");
        let visit = changed(ServiceEvent::Touched(Change::of(&[Topic::Visit])));
        assert!(!visit.concerns(Some(&a)));
        assert!(visit.concerns(None), "the Board says what is new");
        let read = Change::of(&[Topic::Visit, Topic::Read]);
        assert!(changed(ServiceEvent::Touched(read)).concerns(Some(&a)));
    }

    /// A message of an agent falls between the reading of the page and its subscription.
    #[test]
    fn what_changed_just_before_a_page_is_followed_is_told() {
        let (a, lately) = (String::from("a"), Lately::default());
        assert!(!lately.concerns(Some(&a)) && !lately.concerns(None));
        let talk = Change::in_task("a".into(), &[Topic::Talk]);
        lately.add(changed(ServiceEvent::Touched(talk)));
        assert!(lately.concerns(Some(&a)) && lately.concerns(None));
        assert!(!lately.concerns(Some(&String::from("b"))));
    }
}
