//! The live updates. The phone says which views its screen shows and which version of each it
//! holds; it is sent what changes in them, and only that (`live_views`). What it does not name is
//! told as "something changed, read it again".

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use futures_util::{Sink, SinkExt as _};
use honeypot_api::changes::Topic;
use honeypot_client::ServiceEvent;
use honeypot_core::mobile::MobileDevice;
use serde::Deserialize;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::MissedTickBehavior;

use crate::connections::closed;
use crate::dto::LiveMessage;
use crate::gateway::{CLOSING, Inner};
use crate::live_views::{Named, Views};
use crate::routes::Phone;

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
    /// The tasks, or a free chat (`None`), whose agent only finished a paragraph.
    typed: Vec<Option<String>>,
    /// What is new for the person changed: only the Board says it.
    visit: bool,
}

impl Scope {
    fn all() -> Self {
        Self {
            all: true,
            ..Self::default()
        }
    }

    /// Whether a phone that shows this task, or the others (`None`), reads again.
    fn concerns(&self, task: Option<&String>) -> bool {
        self.all
            || match task {
                Some(id) => self.tasks.contains(id),
                None => self.visit || !self.tasks.is_empty(),
            }
    }

    fn types(&self, task: Option<&String>) -> bool {
        self.typed.iter().any(|typed| typed.as_ref() == task)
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

/// What the page says.
#[derive(Deserialize)]
#[serde(untagged)]
enum Heard {
    /// It has what was sent for this view, and can be sent the next change.
    Got { got: Named },
    /// The task it shows now, if it shows one, and the views it holds. An older page names none.
    Watch {
        watch: Option<String>,
        #[serde(default)]
        views: Vec<Named>,
    },
}

/// Follows the events of the service on a thread of its own, for as long as the gateway lives.
pub(crate) fn follow(gateway: &Arc<Inner>) {
    // Before the thread starts: a phone may come, and something change, before it does.
    let mut first = gateway.client().map(|client| client.subscribe());
    let gateway = Arc::downgrade(gateway);
    let started = std::thread::Builder::new()
        .name("phone-events".into())
        .spawn(move || {
            loop {
                let again = || Some(gateway.upgrade()?.client()?.subscribe());
                let Some(events) = first.take().or_else(again) else {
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
        if change.topics == [Topic::Typed] {
            let task = change.task.map(|id| id.to_string());
            if !scope.typed.contains(&task) {
                scope.typed.push(task);
            }
            continue;
        }
        let Some(id) = &change.task else {
            // The page of a task tells it was opened: reading it again for that would be for
            // nothing. Any other change without a task may concern it.
            if change.topics == [Topic::Visit] {
                scope.visit = true;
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
    phone: Phone,
    device: MobileDevice,
    task: Option<String>,
) {
    let mut end = phone.closing.clone();
    tokio::select! {
        () = listen(socket, phone, device, task) => {}
        () = async {
            closed(&mut end).await;
            tokio::time::sleep(CLOSING).await;
        } => {}
    }
}

/// When a phone is told of a change.
#[derive(Default)]
struct Due {
    /// Anything in what it follows.
    change: Option<tokio::time::Instant>,
    /// Only a paragraph: nothing but the page of that agent shows it.
    typed: bool,
}

async fn listen(
    mut socket: WebSocket,
    phone: Phone,
    device: MobileDevice,
    mut task: Option<String>,
) {
    let (gateway, mut closing) = (phone.gateway.clone(), phone.closing.clone());
    let _listens = gateway.0.push.listens(&device.id);
    let mut revision = 0u32;
    let mut signals = gateway.0.live.subscribe();
    let mut views = Views::new(&phone, &device);
    let now = tokio::time::Instant::now;
    let mut due = Due {
        change: gateway.0.lately.concerns(task.as_ref()).then(now),
        typed: false,
    };
    let mut told: Option<tokio::time::Instant> = None;
    let is_known = || gateway.0.devices.contains(&device.id);
    // The phone was checked before the subscription: a revocation in between was not heard.
    let mut known = is_known();
    let mut ping = tokio::time::interval(PING);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    while known {
        let message = tokio::select! {
            signal = signals.recv() => match signal {
                Ok(Signal::Changed(scope)) => {
                    due.typed |= scope.types(task.as_ref()) && views.show_a_conversation();
                    // The page of a chat shows nothing of the tasks.
                    let concerned = match views.show_only_a_chat() {
                        true => scope.all,
                        false => scope.concerns(task.as_ref()),
                    };
                    if concerned {
                        // A phone that follows every task waits a bit.
                        let all = task.is_none() && !views.show_only_a_chat();
                        let rest = told.filter(|_| all).map(|told| told + BOARD_APART);
                        due.change.get_or_insert(rest.map_or(now(), |rest| rest.max(now())));
                    }
                    continue;
                },
                Ok(Signal::Revoked(id)) if id == device.id => {
                    known = false;
                    continue;
                }
                Ok(Signal::Revoked(_)) => continue,
                // Some were missed, a revocation maybe.
                Err(RecvError::Lagged(_)) => {
                    known = is_known();
                    due.change = Some(now());
                    continue;
                }
                Err(RecvError::Closed) => return,
            },
            () = std::future::ready(()), if due.typed => {
                due.typed = false;
                let changes = views.changed(true).await;
                match tell(&mut socket, changes, &is_known).await {
                    Told::All => {}
                    Told::Revoked => known = false,
                    Told::Gone => return,
                }
                continue;
            }
            () = tokio::time::sleep_until(due.change.unwrap_or_else(now)), if due.change.is_some() => {
                due = Due::default();
                told = Some(now());
                let changes = views.changed(false).await;
                match tell(&mut socket, changes, &is_known).await {
                    Told::All => {}
                    Told::Revoked => {
                        known = false;
                        continue;
                    }
                    Told::Gone => return,
                }
                revision = revision.wrapping_add(1);
                match task.is_some() || !views.is_empty() {
                    true => LiveMessage::Revision { revision },
                    false => LiveMessage::Changed,
                }
            }
            _ = ping.tick() => LiveMessage::Ping,
            heard = socket.recv() => match heard {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(Message::Text(text))) => {
                    match serde_json::from_str::<Heard>(&text) {
                        Ok(Heard::Got { got }) => views.got(got),
                        Ok(Heard::Watch { watch, views: shown }) => {
                            let moved = task != watch;
                            task = watch;
                            let lately = gateway.0.lately.concerns(task.as_ref());
                            views.show(shown, lately);
                            if moved {
                                due.change = lately.then(now);
                            }
                        }
                        Err(_) => {}
                    }
                    due.typed |= views.wait();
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

/// How the changes of the views were sent.
#[derive(Debug, PartialEq)]
enum Told {
    All,
    Revoked,
    /// It takes nothing any more.
    Gone,
}

/// Sends what changed in the views. Each one may take seconds on a slow network, and the phone may
/// be revoked meanwhile: what is left is not for it.
async fn tell(
    socket: &mut (impl Sink<Message> + Unpin),
    changes: Vec<LiveMessage>,
    is_known: &impl Fn() -> bool,
) -> Told {
    for message in changes {
        if !is_known() {
            return Told::Revoked;
        }
        if !say(socket, &message).await {
            return Told::Gone;
        }
    }
    match is_known() {
        true => Told::All,
        false => Told::Revoked,
    }
}

async fn say(socket: &mut (impl Sink<Message> + Unpin), message: &LiveMessage) -> bool {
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

    #[test]
    fn a_paragraph_only_concerns_the_page_of_its_agent() {
        let (a, b) = (String::from("a"), String::from("b"));
        let typed = ServiceEvent::Touched(Change::in_task("a".into(), &[Topic::Typed]));
        let scope = changed(typed);
        assert!(scope.types(Some(&a)) && !scope.types(Some(&b)) && !scope.types(None));
        assert!(!scope.concerns(None) && !scope.concerns(Some(&a)));
        let chat = changed(ServiceEvent::Touched(Change::of(&[Topic::Typed])));
        assert!(chat.types(None) && !chat.types(Some(&a)) && !chat.all);
    }

    #[tokio::test]
    async fn a_phone_revoked_between_two_changes_gets_no_other_one() {
        let stale = |path: &str| LiveMessage::Stale { path: path.into() };
        let sent = std::cell::RefCell::new(Vec::new());
        let mut socket = Box::pin(futures_util::sink::unfold((), |(), message: Message| {
            sent.borrow_mut().push(message);
            std::future::ready(Ok::<_, ()>(()))
        }));
        let known = || sent.borrow().is_empty();
        let changes = vec![stale("/api/board"), stale("/api/chats/c1")];
        assert_eq!(tell(&mut socket, changes, &known).await, Told::Revoked);
        assert_eq!(sent.borrow().len(), 1);
    }

    #[test]
    fn a_page_says_what_it_shows_and_what_it_got() {
        let heard = |text| serde_json::from_str::<Heard>(text).expect(text);
        let old = heard(r#"{"watch":null}"#);
        assert!(matches!(old, Heard::Watch { watch: None, views } if views.is_empty()));
        let shows = r#"{"watch":"a","views":[{"path":"/api/board","tag":"x"}]}"#;
        assert!(matches!(heard(shows), Heard::Watch { views, .. } if views.len() == 1));
        let got = heard(r#"{"got":{"path":"/api/board","tag":"x"}}"#);
        assert!(matches!(got, Heard::Got { .. }));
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
