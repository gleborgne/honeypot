//! The link to another machine: its client, and what is known of it now.
//!
//! Each machine runs its own service and owns its tasks; the app reaches it at a local address
//! (the mouth of an SSH tunnel). A thread asks `GET /info` again and again. While the machine does
//! not answer, or is not the one expected, the door of its client is closed: nothing is read or
//! sent, and the cache keeps what it last read.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use honeypot_core::MachineId;
use jiff::Timestamp;

use crate::cache::CachedClient;
use crate::http::{HttpClient, ServiceAddress};
use crate::machine::{MachineInfo, ServiceInfo, Trouble};
use crate::{ServiceClient, ServiceEvent};

/// How often a machine is looked at.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// While it answers.
    pub ready: Duration,
    /// While it does not.
    pub silent: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            ready: Duration::from_secs(5),
            silent: Duration::from_secs(20),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkState {
    /// Not looked at yet.
    Connecting,
    Ready,
    Broken(Trouble),
}

/// What is known of a machine now.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkView {
    pub state: LinkState,
    /// When it last answered, since the app started.
    pub heard: Option<Timestamp>,
    /// What it said of itself then.
    pub machine: Option<MachineInfo>,
    /// When it is looked at again, while it does not answer.
    pub next_try: Option<Instant>,
}

impl Default for LinkView {
    fn default() -> Self {
        Self {
            state: LinkState::Connecting,
            heard: None,
            machine: None,
            next_try: None,
        }
    }
}

impl LinkView {
    pub fn is_ready(&self) -> bool {
        self.state == LinkState::Ready
    }

    pub fn trouble(&self) -> Option<&Trouble> {
        match &self.state {
            LinkState::Broken(trouble) => Some(trouble),
            LinkState::Connecting | LinkState::Ready => None,
        }
    }
}

struct Watched {
    view: LinkView,
    /// "Try again" was asked.
    poked: bool,
    stop: bool,
}

struct Watch {
    state: Mutex<Watched>,
    wake: Condvar,
}

impl Watch {
    fn new(view: LinkView) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(Watched {
                view,
                poked: false,
                stop: false,
            }),
            wake: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Watched> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// The link to one machine. Dropped, it stops looking.
pub struct MachineLink {
    pub client: Arc<dyn ServiceClient>,
    watch: Arc<Watch>,
}

impl MachineLink {
    /// Follows the machine `expected` at `url`. Another machine that answers there (a tunnel that
    /// leads elsewhere) is refused.
    pub fn follow(expected: MachineId, url: &str, token: String, pace: Pace) -> Self {
        let door = Arc::new(AtomicBool::new(false));
        let verified = Arc::new(AtomicBool::new(false));
        let mut http = HttpClient::behind(address(url, token), Arc::clone(&door));
        http.peer = Some(crate::ws::Peer {
            id: expected.to_string(),
            door: door.clone(),
            verified: verified.clone(),
        });
        let http = Arc::new(http);
        let client = Arc::new(CachedClient::keeping(http.clone()));
        let watch = Watch::new(LinkView::default());
        let (seen, cache) = (Arc::clone(&watch), Arc::downgrade(&client));
        thread::Builder::new()
            .name("honeypot-machine".into())
            .spawn(move || {
                loop {
                    let answer = http.info().and_then(|info| known(info, &expected));
                    let ready = answer.is_ok();
                    door.store(ready, Ordering::SeqCst);
                    let wait = if ready { pace.ready } else { pace.silent };
                    if note(&seen, answer, wait)
                        && let Some(cache) = cache.upgrade()
                    {
                        cache.read_again();
                    }
                    // Only extend the interval while the live socket confirms the
                    // same machine and the service enforces identity on every call.
                    if !rest(&seen, wait, ready, &verified) {
                        // Who still holds the client talks to a removed machine no more.
                        door.store(false, Ordering::SeqCst);
                        return;
                    }
                }
            })
            .expect("machine thread");
        Self { client, watch }
    }

    /// A machine of the demo, in a given state.
    pub fn fixed(client: Arc<dyn ServiceClient>, view: LinkView) -> Self {
        Self {
            client,
            watch: Watch::new(view),
        }
    }

    pub fn view(&self) -> LinkView {
        self.watch.lock().view.clone()
    }

    pub fn events(&self) -> Receiver<ServiceEvent> {
        self.client.subscribe()
    }

    /// Looks at the machine now, without waiting for the next time.
    pub fn try_again(&self) {
        self.watch.lock().poked = true;
        self.watch.wake.notify_all();
    }
}

impl Drop for MachineLink {
    fn drop(&mut self) {
        self.watch.lock().stop = true;
        self.watch.wake.notify_all();
    }
}

/// Looks once at a machine that is not added yet: who answers at this address, with this key?
/// Blocks: call it off the UI thread.
pub fn look(url: &str, token: String) -> Result<MachineInfo, Trouble> {
    let info = HttpClient::new(address(url, token)).info()?;
    info.machine.ok_or(Trouble::ServiceTooOld(info.version))
}

fn address(url: &str, token: String) -> ServiceAddress {
    ServiceAddress {
        base_url: url.trim_end_matches('/').to_owned(),
        token: Some(token),
        token_file: None,
    }
}

fn known(info: ServiceInfo, expected: &MachineId) -> Result<MachineInfo, Trouble> {
    match info.machine {
        Some(machine) if machine.id == *expected => Ok(machine),
        Some(machine) => Err(Trouble::OtherMachine(machine.name)),
        None => Err(Trouble::ServiceTooOld(info.version)),
    }
}

/// Writes down an answer; `true` when the state is another one.
fn note(watch: &Watch, answer: Result<MachineInfo, Trouble>, wait: Duration) -> bool {
    let mut watched = watch.lock();
    let view = &mut watched.view;
    let state = match answer {
        Ok(machine) => {
            view.heard = Some(Timestamp::now());
            view.machine = Some(machine);
            view.next_try = None;
            LinkState::Ready
        }
        Err(trouble) => {
            view.next_try = Some(Instant::now() + wait);
            LinkState::Broken(trouble)
        }
    };
    let changed = view.state != state;
    view.state = state;
    changed
}

/// Waits for the next look; `false` when the link is gone.
fn rest(watch: &Watch, wait: Duration, ready: bool, verified: &AtomicBool) -> bool {
    let start = Instant::now();
    let mut until = start + wait;
    let mut watched = watch.lock();
    loop {
        if watched.stop {
            return false;
        }
        let left = until.saturating_duration_since(Instant::now());
        if std::mem::take(&mut watched.poked) {
            return true;
        }
        if left.is_zero() {
            if !ready
                || !verified.load(Ordering::SeqCst)
                || wait.is_zero()
                || start.elapsed() >= Duration::from_secs(60)
            {
                return true;
            }
            until = Instant::now() + wait;
            continue;
        }
        watched = watch
            .wake
            .wait_timeout(watched, left)
            .unwrap_or_else(|p| p.into_inner())
            .0;
    }
}

#[cfg(test)]
mod tests;
