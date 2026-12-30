//! Human control of a running execution (§8): pause / resume, "cancel this step",
//! "go back before step X".
//!
//! Every running step holds a [`StepFrame`] on a stack (steps nest: loops and
//! sub-orchestrations run their own steps inside theirs). A frame knows the step list it
//! belongs to, so "go back before X" interrupts the innermost step whose list holds X and
//! jumps there, as a `goto` would. Interrupting a step drops what runs inside it (agent
//! sessions, inner steps); [`ExecutionCtx::clean_interrupted`] then releases what they held.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use honeypot_core::{ExecutionEvent, RequestId, StepId, StepState};
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;
use tokio::time::Instant;

use crate::error::EngineError;
use crate::sync::lock;
use crate::tools::AgentStatus;

use super::ctx::ExecutionCtx;
use super::hold::Counted;

/// What the human asked of a running step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InterruptKind {
    /// "Cancel this step": it fails, and its `on_error` decides what follows.
    CancelStep,
    /// "Go back before step `to`": restore its checkpoint and run again from there.
    Rewind {
        /// Id of `to` in the step list of the interrupted frame (the `goto` target).
        local: String,
        to: StepId,
        forced: bool,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct Interrupt {
    pub kind: InterruptKind,
    /// The interrupted step, then every step running inside it (innermost last).
    pub steps: Vec<StepId>,
}

struct Frame {
    token: u64,
    step: StepId,
    /// The step list this step belongs to: `(local id, journal id)`.
    siblings: Vec<(String, StepId)>,
    /// False while the step waits on its own failure question: it is not running.
    cancellable: bool,
    tx: mpsc::UnboundedSender<Interrupt>,
}

/// Pause flag and running steps of one execution.
pub(crate) struct Control {
    paused: watch::Sender<bool>,
    frames: std::sync::Mutex<Vec<Frame>>,
    next: AtomicU64,
    /// Above zero while the run waits before a step it did not start.
    between_steps: AtomicUsize,
    /// Above zero inside a loop or a sub-orchestration.
    nested: AtomicUsize,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            paused: watch::Sender::new(false),
            frames: std::sync::Mutex::new(Vec::new()),
            next: AtomicU64::new(1),
            between_steps: AtomicUsize::new(0),
            nested: AtomicUsize::new(0),
        }
    }
}

impl Control {
    pub fn is_paused(&self) -> bool {
        *self.paused.borrow()
    }

    /// Sets the flag; true when it changed.
    pub fn set_paused(&self, paused: bool) -> bool {
        self.paused.send_if_modified(|p| {
            let changed = *p != paused;
            *p = paused;
            changed
        })
    }

    /// Resolves at once when not paused, otherwise when the human resumes.
    pub async fn wait_resumed(&self) {
        let mut rx = self.paused.subscribe();
        let _ = rx.wait_for(|paused| !*paused).await;
    }

    /// The run waits before a step, until the guard is dropped.
    pub fn between_steps(&self) -> Counted<'_> {
        Counted::one(&self.between_steps)
    }

    pub fn is_between_steps(&self) -> bool {
        self.between_steps.load(Ordering::SeqCst) > 0
    }

    /// The run is inside a step made of steps, until the guard is dropped: after a restart of
    /// the service such a step starts again from its beginning.
    pub fn nested(&self) -> Counted<'_> {
        Counted::one(&self.nested)
    }

    pub fn is_nested(&self) -> bool {
        self.nested.load(Ordering::SeqCst) > 0
    }

    /// Journal ids of the running steps, outermost first.
    pub fn running_steps(&self) -> Vec<StepId> {
        lock(&self.frames).iter().map(|f| f.step.clone()).collect()
    }

    /// Interrupts the step to cancel: `step`, or the innermost running one.
    pub fn cancel_step(&self, step: Option<&StepId>) -> Result<StepId, EngineError> {
        let frames = lock(&self.frames);
        let index = match step {
            Some(step) => frames.iter().rposition(|f| &f.step == step),
            None => frames.len().checked_sub(1),
        };
        let Some(index) = index.filter(|i| frames[*i].cancellable) else {
            return Err(EngineError::StepNotRunning(step.cloned()));
        };
        let target = frames[index].step.clone();
        send(&frames, index, InterruptKind::CancelStep);
        Ok(target)
    }

    /// Interrupts the innermost step whose list holds `to`, to jump back there.
    pub fn rewind(&self, to: &StepId, forced: bool) -> Result<(), EngineError> {
        let frames = lock(&self.frames);
        let found = frames.iter().enumerate().rev().find_map(|(i, f)| {
            f.siblings
                .iter()
                .find(|(_, id)| id == to)
                .map(|(local, _)| (i, local.clone()))
        });
        let Some((index, local)) = found else {
            return Err(EngineError::RewindUnreachable(to.clone()));
        };
        send(
            &frames,
            index,
            InterruptKind::Rewind {
                local,
                to: to.clone(),
                forced,
            },
        );
        Ok(())
    }
}

fn send(frames: &[Frame], index: usize, kind: InterruptKind) {
    let steps = frames[index..].iter().map(|f| f.step.clone()).collect();
    // A closed channel means the step just ended: the request simply comes too late.
    let _ = frames[index].tx.send(Interrupt { kind, steps });
}

/// The frame of one running step; leaves the stack when dropped.
pub(crate) struct StepFrame {
    ctx: Arc<ExecutionCtx>,
    token: u64,
    rx: mpsc::UnboundedReceiver<Interrupt>,
}

impl StepFrame {
    pub fn enter(ctx: &Arc<ExecutionCtx>, step: &StepId, siblings: Vec<(String, StepId)>) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let token = ctx.control.next.fetch_add(1, Ordering::SeqCst);
        lock(&ctx.control.frames).push(Frame {
            token,
            step: step.clone(),
            siblings,
            cancellable: true,
            tx,
        });
        Self {
            ctx: Arc::clone(ctx),
            token,
            rx,
        }
    }

    pub fn set_cancellable(&self, cancellable: bool) {
        if let Some(frame) = lock(&self.ctx.control.frames)
            .iter_mut()
            .find(|f| f.token == self.token)
        {
            frame.cancellable = cancellable;
        }
    }

    /// Runs `fut` unless the human interrupts the step first (`fut` is then dropped).
    pub async fn guard<F: Future>(&mut self, fut: F) -> Result<F::Output, Interrupt> {
        tokio::select! {
            output = fut => Ok(output),
            Some(interrupt) = self.rx.recv() => Err(interrupt),
        }
    }
}

/// The time given to stopped agents: a little more than their harness takes to kill a process
/// that does not end by itself.
pub(super) const STOP_LIMIT: Duration = Duration::from_secs(7);

/// Waits, not for ever, until the processes of the agents of `stopped` tasks are gone: they
/// were told to end, and what follows touches the files they work in.
pub(super) async fn processes_gone(stopped: impl Iterator<Item = &AbortHandle>) {
    let deadline = Instant::now() + STOP_LIMIT;
    // An aborted task drops its session at its next poll.
    for task in stopped {
        while !task.is_finished() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    honeypot_process::wait_stopped(deadline.saturating_duration_since(Instant::now())).await;
}

impl Drop for StepFrame {
    fn drop(&mut self) {
        lock(&self.ctx.control.frames).retain(|f| f.token != self.token);
    }
}

impl ExecutionCtx {
    /// After an interrupt: withdraws the pending requests of `steps`, stops their agents
    /// (sub-agents included) and marks the inner steps (all but the first) as failed.
    pub async fn clean_interrupted(
        &self,
        steps: &[StepId],
        reason: &str,
    ) -> Result<(), EngineError> {
        let set: BTreeSet<&StepId> = steps.iter().collect();
        // The human talks to them: their work is not that of the step any more.
        let talking = self.talking();
        let withdrawn: Vec<RequestId> = self.withdraw_requests(|step, agent| {
            set.contains(step) && !agent.is_some_and(|a| talking.contains(a))
        });
        if !withdrawn.is_empty() {
            self.append(ExecutionEvent::RequestsWithdrawn {
                requests: withdrawn,
                reason: Some(reason.to_owned()),
            })?;
        }
        let mut stopped = Vec::new();
        let agents = {
            let _guard = lock(&self.spawn_lock);
            let mut agents = self.live_agents(|step| set.contains(step));
            agents.retain(|(id, _, _)| !talking.contains(id));
            for (_, _, team) in &agents {
                stopped.extend(team.shut_down());
            }
            agents
        };
        for (id, slot, _) in agents {
            slot.release().await;
            self.set_agent_status(&id, AgentStatus::Failed);
            self.release_all_claims(&id);
        }
        processes_gone(stopped.iter()).await;
        for step in steps.iter().skip(1) {
            self.set_step(step, StepState::Failed, Some(reason.to_owned()))?;
        }
        Ok(())
    }
}
