//! Installing an agent and signing in to it, from the first-launch guide: the service, which does
//! the sign-in later, does not run yet.
//!
//! One process-wide state, as in `harness_check`: a thread does the work, the guide reads where it
//! is. In quiet and mock modes nothing is launched ([`crate::quiet`]). No UI here.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use honeypot_harness::claude::ClaudeAccount;
use honeypot_harness::installer;
use honeypot_harness::sign_in::{self, SignIn};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::harness_models::kind;
use crate::{harness_check, quiet};

/// Where the setup of one agent is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    Installing,
    /// What the installer said, if it said something.
    InstallFailed(String),
    SigningIn {
        /// The page to open, once the agent gave it.
        url: Option<String>,
        /// The page gives a code to bring back.
        needs_code: bool,
    },
    SignInFailed,
}

impl Stage {
    /// A program runs for it.
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Installing | Self::SigningIn { .. })
    }
}

enum Order {
    Code(String),
    Cancel,
}

#[derive(Default)]
struct State {
    stages: BTreeMap<String, Stage>,
    orders: BTreeMap<String, UnboundedSender<Order>>,
    /// Mock mode: nothing is launched.
    fixed: bool,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Mock mode: what the guide shows, and nothing real.
pub fn set_fixed(stages: BTreeMap<String, Stage>) {
    let mut st = state();
    st.stages = stages;
    st.fixed = true;
}

pub fn stage(harness: &str) -> Option<Stage> {
    state().stages.get(harness).cloned()
}

/// Is something being installed or signed in?
pub fn busy() -> bool {
    let st = state();
    !st.fixed && st.stages.values().any(Stage::is_running)
}

/// Whether the guide can install this agent by itself.
pub fn can_install(harness: &str) -> bool {
    kind(harness).is_some_and(installer::can_install)
}

/// Whether the guide can sign in to this agent. The others ask by themselves when they start.
pub fn can_sign_in(harness: &str) -> bool {
    matches!(harness, "claude" | "codex")
}

/// Installs the agent, then looks at it again.
pub fn install(harness: &str) {
    let Some(kind) = kind(harness) else { return };
    run(
        harness,
        Stage::Installing,
        move |_, mut orders| async move {
            tokio::select! {
                result = installer::install(kind) => match result {
                    Ok(()) => None,
                    Err(error) => Some(Stage::InstallFailed(error.to_string())),
                },
                () = cancelled(&mut orders) => None,
            }
        },
    );
}

/// Opens the sign-in page of the agent in the browser, and waits for the person.
pub fn sign_in(harness: &str) {
    let first = Stage::SigningIn {
        url: None,
        needs_code: false,
    };
    run(harness, first, |harness, orders| async move {
        let started = match harness.as_str() {
            "claude" => ClaudeAccount::shared().start_sign_in(),
            _ => sign_in::start_codex(),
        };
        match started {
            Ok(command) => follow(&harness, command, orders).await,
            Err(_) => Some(Stage::SignInFailed),
        }
    });
}

/// Gives the agent the code the page showed.
pub fn submit_code(harness: &str, code: String) {
    order(harness, Order::Code(code));
}

/// Gives up; a failure is forgotten.
pub fn cancel(harness: &str) {
    order(harness, Order::Cancel);
    let mut st = state();
    if st.stages.get(harness).is_some_and(|s| !s.is_running()) {
        st.stages.remove(harness);
    }
}

fn order(harness: &str, order: Order) {
    if let Some(orders) = state().orders.get(harness) {
        let _ = orders.send(order);
    }
}

/// Returns when the person gives up. The end of the channel is not that: it never returns then.
async fn cancelled(orders: &mut UnboundedReceiver<Order>) {
    loop {
        match orders.recv().await {
            Some(Order::Cancel) => return,
            Some(Order::Code(_)) => {}
            None => std::future::pending().await,
        }
    }
}

async fn follow(
    harness: &str,
    mut command: SignIn,
    mut orders: UnboundedReceiver<Order>,
) -> Option<Stage> {
    let mut updates = command.updates();
    let mut told = true;
    loop {
        tokio::select! {
            changed = updates.changed(), if told => {
                told = changed.is_ok();
                let progress = updates.borrow_and_update().clone();
                let stage = Stage::SigningIn { url: progress.url, needs_code: progress.needs_code };
                state().stages.insert(harness.to_owned(), stage);
            }
            order = orders.recv() => match order {
                Some(Order::Code(code)) => {
                    if command.submit_code(&code).await.is_err() {
                        return Some(Stage::SignInFailed);
                    }
                }
                Some(Order::Cancel) | None => {
                    command.cancel().await;
                    return None;
                }
            },
            signed_in = command.wait() => return (!signed_in).then_some(Stage::SignInFailed),
        }
    }
}

/// Runs `job` on a thread with a small runtime of its own. `None`: nothing is left to say, and the
/// state of the agent on this machine was read again before the stage goes away.
fn run<F>(
    harness: &str,
    first: Stage,
    job: impl FnOnce(String, UnboundedReceiver<Order>) -> F + Send + 'static,
) where
    F: Future<Output = Option<Stage>>,
{
    let (sender, orders) = unbounded_channel();
    {
        let mut st = state();
        let running = st.stages.get(harness).is_some_and(Stage::is_running);
        if st.fixed || running || quiet::is_on() {
            return;
        }
        st.stages.insert(harness.to_owned(), first);
        st.orders.insert(harness.to_owned(), sender);
    }
    let name = harness.to_owned();
    let work = move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let last = match runtime {
            Ok(runtime) => runtime.block_on(async {
                let last = job(name.clone(), orders).await;
                ClaudeAccount::shared().forget().await;
                last
            }),
            Err(error) => Some(Stage::InstallFailed(error.to_string())),
        };
        harness_check::check_now();
        let mut st = state();
        st.orders.remove(&name);
        match last {
            Some(stage) => st.stages.insert(name, stage),
            None => st.stages.remove(&name),
        };
    };
    let spawned = std::thread::Builder::new()
        .name("honeypot-tool-setup".into())
        .spawn(work);
    if spawned.is_err() {
        state().stages.remove(harness);
    }
}

#[cfg(test)]
mod tests {
    use super::{Stage, can_install, can_sign_in, kind};
    use crate::harness_check::KNOWN;

    #[test]
    fn every_known_harness_has_a_kind() {
        for harness in KNOWN {
            assert!(kind(harness).is_some(), "{harness}");
        }
        assert!(kind("other").is_none() && !can_install("other"));
        assert!(can_install("claude") && can_sign_in("codex") && !can_sign_in("pi"));
    }

    #[test]
    fn a_failure_is_not_running() {
        assert!(Stage::Installing.is_running());
        assert!(!Stage::SignInFailed.is_running());
        assert!(!Stage::InstallFailed(String::new()).is_running());
    }
}
