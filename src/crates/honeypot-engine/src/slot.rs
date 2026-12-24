//! The scheduler slot of one agent run, shared between the session driver and the
//! tools the agent calls (which may run on another task, e.g. the MCP server).
//!
//! While the agent waits (human, permission, sub-agents), its slot goes back to the
//! scheduler; it is taken back, with priority, when the last wait ends.

use std::future::Future;
use std::sync::Mutex;

use crate::scheduler::{AgentRunId, Permit, WaitReason, YieldedAgent};
use crate::sync::lock;

#[derive(Debug, Default)]
pub(crate) struct AgentSlot {
    state: Mutex<SlotState>,
}

#[derive(Debug, Default)]
struct SlotState {
    permit: Option<Permit>,
    yielded: Option<YieldedAgent>,
    /// Number of waits in progress (an agent can wait on several things at once).
    waits: usize,
    /// Set by [`AgentSlot::release`]: a resume finishing afterwards drops its permit.
    released: bool,
}

/// Keeps the wait count right when a wait is cancelled (its future dropped, e.g.
/// when the MCP client of the agent disconnects).
struct WaitGuard<'a> {
    slot: &'a AgentSlot,
    armed: bool,
}

impl Drop for WaitGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut state = lock(&self.slot.state);
            state.waits = state.waits.saturating_sub(1);
            // The slot stays yielded: the agent is either stopped (parked, cancelled)
            // or takes it back with its next wait/`set`.
        }
    }
}

impl AgentSlot {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn set(&self, permit: Permit) {
        let mut state = lock(&self.state);
        state.permit = Some(permit);
        state.yielded = None;
        state.released = false;
    }

    /// Runs `fut` with the slot given back to the scheduler. Without a permit (not
    /// granted yet, or already released) it simply awaits `fut`. Cancellation-safe.
    pub async fn wait<F: Future>(&self, reason: WaitReason, fut: F) -> F::Output {
        {
            let mut state = lock(&self.state);
            if state.waits == 0
                && let Some(permit) = state.permit.take()
            {
                state.yielded = Some(permit.yield_slot(reason));
            }
            state.waits += 1;
        }
        let mut guard = WaitGuard {
            slot: self,
            armed: true,
        };
        let output = fut.await;
        guard.armed = false;
        let yielded = {
            let mut state = lock(&self.state);
            state.waits = state.waits.saturating_sub(1);
            if state.waits == 0 {
                state.yielded.take()
            } else {
                None
            }
        };
        if let Some(yielded) = yielded {
            let permit = yielded.resume().await;
            let mut state = lock(&self.state);
            if state.released {
                drop(permit);
            } else if state.waits > 0 {
                // A new wait started while resuming: give the slot back again.
                state.yielded = Some(permit.yield_slot(reason));
            } else {
                state.permit = Some(permit);
            }
        }
        output
    }

    /// A call of the agent waits: for the human, or for other agents.
    pub fn is_waiting(&self) -> bool {
        lock(&self.state).waits > 0
    }

    /// Scheduler id of the run while its slot is given back (waiting), if it is.
    pub fn yielded_id(&self) -> Option<AgentRunId> {
        lock(&self.state).yielded.as_ref().map(YieldedAgent::id)
    }

    /// The agent is done: its run leaves the scheduler.
    pub async fn release(&self) {
        let mut state = lock(&self.state);
        state.permit = None;
        state.yielded = None;
        state.released = true;
    }
}
