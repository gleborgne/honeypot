//! The service is about to stop for an update of HoneyPot: every agent ends the turn it plays,
//! and nothing new starts. Not a pause: the runs keep their status, and what the human paused
//! stays paused.
//!
//! An answer to a question waits too: the agent reads it after the restart (see `restart`).
//! An answer to a permission goes on at once: it belongs to what the agent is doing.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use honeypot_core::projection::PendingKind;
use honeypot_core::{ChatId, ExecutionId, HumanRequestKind};
use tokio::sync::watch;

use crate::sync::lock;
use crate::tools::{AgentId, AgentStatus};

use super::Engine;
use super::ctx::ExecutionCtx;

/// Whether the work is held, for the whole engine.
pub(crate) struct Hold {
    on: watch::Sender<bool>,
    /// Sessions of the concierge at work.
    concierge: AtomicUsize,
}

impl Default for Hold {
    fn default() -> Self {
        Self {
            on: watch::Sender::new(false),
            concierge: AtomicUsize::new(0),
        }
    }
}

impl Hold {
    pub fn is_on(&self) -> bool {
        *self.on.borrow()
    }

    /// Resolves at once when the work is not held.
    pub async fn released(&self) {
        let _ = self.on.subscribe().wait_for(|on| !*on).await;
    }

    /// Counts a session of the concierge until the guard is dropped.
    pub fn concierge_works(&self) -> Counted<'_> {
        Counted::one(&self.concierge)
    }
}

/// One more in a count, until it is dropped.
pub(crate) struct Counted<'a>(&'a AtomicUsize);

impl<'a> Counted<'a> {
    pub fn one(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What a held agent does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldAgentState {
    /// It ends its turn: nothing stops before.
    Working,
    /// It waits for the human.
    WaitsForHuman,
    /// It does nothing now.
    AtRest,
}

/// One unfinished agent of a live run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldAgent {
    pub id: AgentId,
    /// Its short name, else the one of its profile.
    pub name: String,
    pub state: HeldAgentState,
}

/// One live run, while the work is held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRun {
    pub execution: ExecutionId,
    /// It can be cut now and go on later without losing anything.
    pub at_rest: bool,
    /// It goes on by itself after the restart: the human did not pause it, and is not asked what
    /// to do after a failure.
    pub goes_on: bool,
    /// It is inside a loop or a sub-orchestration: cut now, it plays that step again from its
    /// beginning.
    pub starts_step_again: bool,
    /// It, or one of its agents, waits for the human.
    pub waits_for_human: bool,
    pub agents: Vec<HeldAgent>,
}

impl ExecutionCtx {
    /// Runs `fut`, then keeps its result while the work is held.
    pub async fn then_held<F: Future>(&self, fut: F) -> F::Output {
        let output = fut.await;
        if self.waits_for_update() {
            self.services.hold.released().await;
        }
        output
    }

    fn held(&self) -> HeldRun {
        // Read before the agents: one that asks meanwhile only makes the run look busy.
        let (asked_by, asks_itself, failed) = self.journal.with_state(|state| {
            let mut agents = Vec::new();
            let mut itself = false;
            let mut failed = false;
            for asked in state.pending.values() {
                match &asked.kind {
                    PendingKind::Human { agent, kind, .. } => match agent {
                        Some(agent) => agents.push(agent.clone()),
                        None => {
                            itself = true;
                            failed |= *kind == HumanRequestKind::StepFailure;
                        }
                    },
                    PendingKind::Permission { agent, .. } => agents.push(agent.clone()),
                }
            }
            (agents, itself, failed)
        });
        let steps = self.control.running_steps();
        let mut led = false;
        let agents: Vec<HeldAgent> = lock(&self.agents)
            .values()
            .filter(|e| e.info.status.is_live())
            .map(|e| {
                led |= e.info.parent.is_none() && steps.contains(&e.info.step);
                let state = if asked_by.iter().any(|a| a == e.info.id.as_str()) {
                    HeldAgentState::WaitsForHuman
                } else if e.info.status == AgentStatus::Running && !e.slot.is_waiting() {
                    HeldAgentState::Working
                } else {
                    HeldAgentState::AtRest
                };
                HeldAgent {
                    id: e.info.id.clone(),
                    name: e.info.label.clone().unwrap_or_else(|| e.info.name.clone()),
                    state,
                }
            })
            .collect();
        let works = agents.iter().any(|a| a.state == HeldAgentState::Working);
        // Between two steps, at a question of the run itself, or in a step whose first agent
        // comes back. Elsewhere the engine is at work: a check, a commit, the end of a step.
        let stands = self.control.is_between_steps() || asks_itself || led || !self.is_driven();
        // A review that is cut is lost.
        let whole = !self.control.is_nested()
            && (!self.resolved.read_only || self.control.is_between_steps());
        HeldRun {
            execution: self.id.clone(),
            at_rest: !works && stands && whole,
            goes_on: self.is_driven() && !self.control.is_paused() && !failed,
            starts_step_again: self.control.is_nested(),
            waits_for_human: asks_itself || !asked_by.is_empty(),
            agents,
        }
    }
}

impl Engine {
    /// Holds the work, or lets it go on: the agents end their turn, nothing new starts.
    /// Idempotent.
    pub fn hold_work(&self, on: bool) {
        self.services.hold.on.send_replace(on);
    }

    pub fn is_work_held(&self) -> bool {
        self.services.hold.is_on()
    }

    /// Every live run, and the finished ones whose agent answers the human.
    pub fn held_runs(&self) -> Vec<HeldRun> {
        let live: Vec<Arc<ExecutionCtx>> =
            lock(&self.services.executions).values().cloned().collect();
        let mut runs: Vec<HeldRun> = live.iter().map(|ctx| ctx.held()).collect();
        runs.sort_by(|a, b| a.execution.cmp(&b.execution));
        runs
    }

    /// The chats whose agent is answering now.
    pub fn chats_at_work(&self) -> Vec<ChatId> {
        self.services.chats.at_work()
    }

    /// Whether the concierge is writing something.
    pub fn concierge_at_work(&self) -> bool {
        self.services.hold.concierge.load(Ordering::SeqCst) > 0
    }
}
