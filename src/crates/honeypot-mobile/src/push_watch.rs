//! When a phone is told: something new waits for the human, and the page is not in front of them.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use honeypot_core::answered::DeviceRef;
use jiff::Timestamp;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};

use crate::devices::PushTo;
use crate::gateway::Inner;
use crate::live::Signal;
use crate::pc::{Pc, no_longer_paired};
use crate::push::{Https, PushPost, Pushed, push};
use crate::views::board::waiting;

/// What comes together is told once. Also the time an answer given on the PC has to arrive.
const GATHER: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Waiting {
    pub requests: BTreeSet<String>,
    pub chats: usize,
}

impl Waiting {
    /// Something waits that did not before.
    fn grew_from(&self, before: &Self) -> bool {
        self.chats > before.chats || !self.requests.is_subset(&before.requests)
    }
}

pub(crate) struct Push {
    post: Arc<dyn PushPost>,
    /// What waited the last time. `None`: never looked.
    known: Mutex<Option<Waiting>>,
    listening: Listening,
}

impl Push {
    pub fn new(post: Arc<dyn PushPost>) -> Self {
        Self {
            post,
            known: Mutex::default(),
            listening: Listening::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, Option<Waiting>> {
        self.known.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// As if nothing had been waiting.
    #[cfg(test)]
    pub fn forget_what_waits(&self) {
        *self.known() = Some(Waiting::default());
    }

    /// The page of this phone is in front of the human until the guard is dropped.
    pub fn listens(&self, device: &str) -> Listens {
        self.listening.count(device, |n| n + 1);
        Listens {
            all: self.listening.clone(),
            device: device.to_owned(),
        }
    }
}

impl Default for Push {
    fn default() -> Self {
        Self::new(Arc::new(Https))
    }
}

/// How many live connections each phone holds: the page closes its own when it is hidden.
#[derive(Clone, Default)]
struct Listening(Arc<Mutex<HashMap<String, usize>>>);

impl Listening {
    fn count(&self, device: &str, change: impl FnOnce(usize) -> usize) -> usize {
        let mut all = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let now = change(all.get(device).copied().unwrap_or_default());
        match now {
            0 => all.remove(device),
            now => all.insert(device.to_owned(), now),
        };
        now
    }
}

pub(crate) struct Listens {
    all: Listening,
    device: String,
}

impl Drop for Listens {
    fn drop(&mut self) {
        self.all.count(&self.device, |n| n.saturating_sub(1));
    }
}

/// What waits now. `None`: the service does not say.
fn look(gateway: &Inner) -> Option<Waiting> {
    let client = gateway.client()?;
    // This only reads.
    let never = || Err(no_longer_paired());
    let nobody = DeviceRef {
        id: String::new().into(),
        name: String::new(),
    };
    waiting(&Pc::new(&*client, &never, nobody)).ok()
}

/// A phone has just asked to be told: what waits already is not news.
pub(crate) fn begin(gateway: &Inner) {
    if gateway.devices.push_targets().len() <= 1 {
        let now = look(gateway);
        *gateway.push.known() = now;
    }
}

/// Looks again, and gives the phones to tell.
pub(crate) fn news(gateway: &Inner) -> Vec<PushTo> {
    let targets = gateway.devices.push_targets();
    if targets.is_empty() {
        return Vec::new();
    }
    let Some(now) = look(gateway) else {
        return Vec::new();
    };
    let before = gateway.push.known().replace(now.clone());
    if !before.is_some_and(|before| now.grew_from(&before)) {
        return Vec::new();
    }
    let away = |to: &PushTo| gateway.push.listening.count(&to.device, |n| n) == 0;
    targets.into_iter().filter(away).collect()
}

/// Nothing here holds the gateway while a push service takes its time.
pub(crate) fn tell(gateway: &Weak<Inner>, post: &dyn PushPost, phones: Vec<PushTo>) {
    for to in phones {
        match push(post, &to.endpoint, &to.key, Timestamp::now()) {
            Pushed::Taken => {}
            Pushed::Failed(status) => tracing::warn!(status, "a phone was not told"),
            Pushed::Gone => {
                let Some(gateway) = gateway.upgrade() else {
                    return;
                };
                if let Err(error) = gateway.devices.stop_push(&to.device, Some(&to.endpoint)) {
                    tracing::warn!(%error, "a phone that left is still called");
                }
            }
        }
    }
}

/// Watches on a thread of its own, for as long as the gateway lives.
pub(crate) fn follow(gateway: &Arc<Inner>) {
    let mut live = gateway.live.subscribe();
    let post = Arc::clone(&gateway.push.post);
    let gateway = Arc::downgrade(gateway);
    let started = std::thread::Builder::new()
        .name("phone-push".into())
        .spawn(move || {
            let look_again = || {
                let phones = gateway.upgrade().map(|gateway| news(&gateway));
                tell(&gateway, &*post, phones.unwrap_or_default());
            };
            look_again();
            loop {
                match live.blocking_recv() {
                    Ok(Signal::Revoked(_)) => continue,
                    Ok(Signal::Changed(_)) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                }
                std::thread::sleep(GATHER);
                while !matches!(
                    live.try_recv(),
                    Err(TryRecvError::Empty | TryRecvError::Closed)
                ) {}
                look_again();
            }
        });
    if let Err(error) = started {
        tracing::error!(%error, "the phones get no notification");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_new_is_told() {
        let waiting = |ids: &[&str], chats| Waiting {
            requests: ids.iter().map(|id| (*id).to_owned()).collect(),
            chats,
        };
        let before = waiting(&["a", "b"], 1);
        assert!(!waiting(&["a", "b"], 1).grew_from(&before));
        assert!(!waiting(&["a"], 0).grew_from(&before), "one was answered");
        assert!(
            waiting(&["a", "c"], 1).grew_from(&before),
            "as many, not the same"
        );
        assert!(waiting(&["a"], 2).grew_from(&before));
    }

    #[test]
    fn a_phone_listens_until_its_last_page_leaves() {
        let push = Push::default();
        let (one, two) = (push.listens("a"), push.listens("a"));
        drop(one);
        assert_eq!(push.listening.count("a", |n| n), 1);
        drop(two);
        assert_eq!(push.listening.count("a", |n| n), 0);
    }
}
