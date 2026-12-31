//! The live updates: "something changed, read the screen again". Never what changed: the phone
//! reads it through the routes, which check it.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use honeypot_client::ServiceEvent;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;

use crate::connections::closed;
use crate::dto::LiveMessage;
use crate::gateway::{CLOSING, Gateway, Inner};

pub(crate) const BUFFER: usize = 64;
/// The phone takes a minute of silence for a dead connection.
const PING: Duration = Duration::from_secs(25);
/// Changes come in bursts: one message for all of them.
const GATHER: Duration = Duration::from_millis(300);
/// The least time between two messages: agents at work change something all the time, and a phone
/// reads its whole screen again each time.
const APART: Duration = Duration::from_millis(1_500);
/// How often the thread checks that the gateway is still there.
const LOOK: Duration = Duration::from_secs(1);
/// A phone that takes nothing for this long is gone.
const SEND: Duration = Duration::from_secs(10);

const GOODBYE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Signal {
    Changed(Vec<String>),
    /// The id of a phone.
    Revoked(String),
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

/// Empty scope means the whole screen. Never lose a global change in a burst.
fn batch(events: impl Iterator<Item = ServiceEvent>) -> Signal {
    let mut tasks = Vec::new();
    for event in events {
        match event {
            ServiceEvent::TaskChanged(id) => {
                if !tasks.contains(&id.to_string()) {
                    if tasks.len() == BUFFER {
                        return Signal::Changed(Vec::new());
                    }
                    tasks.push(id.to_string());
                }
            }
            _ => return Signal::Changed(Vec::new()),
        }
    }
    Signal::Changed(tasks)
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

fn relevant(task: Option<&String>, tasks: &[String]) -> bool {
    tasks.is_empty() || task.is_none_or(|id| tasks.contains(id))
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
    task: Option<String>,
    mut closing: watch::Receiver<bool>,
) {
    let _listens = gateway.0.push.listens(&device);
    let mut revision = 0u32;
    let mut signals = gateway.0.live.subscribe();
    // The phone was checked before the subscription: a revocation in between was not heard.
    let mut known = gateway.0.devices.contains(&device);
    let mut ping = tokio::time::interval(PING);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    while known {
        let message = tokio::select! {
            signal = signals.recv() => match signal {
                Ok(Signal::Changed(tasks)) => {
                    if !relevant(task.as_ref(), &tasks) {
                        continue;
                    }
                    if task.is_some() {
                        revision = revision.wrapping_add(1);
                        LiveMessage::Revision { revision }
                    } else {
                        LiveMessage::Changed
                    }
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
            _ = ping.tick() => LiveMessage::Ping,
            heard = socket.recv() => match heard {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                // The phone has nothing to say here.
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

    #[test]
    fn unrelated_work_does_not_refresh_a_task_but_global_changes_still_do() {
        let a = String::from("a");
        let change = || ServiceEvent::TaskChanged("b".into());
        let Signal::Changed(tasks) = batch((0..40).map(|_| change())) else {
            panic!()
        };
        assert!(!relevant(Some(&a), &tasks));
        assert!(relevant(None, &tasks));
        assert!(relevant(Some(&String::from("b")), &tasks));
        assert_eq!(
            batch([change(), ServiceEvent::Changed].into_iter()),
            Signal::Changed(vec![])
        );
    }
}
