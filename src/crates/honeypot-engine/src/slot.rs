//! The scheduler slot of one agent run, shared between the session driver and the
//! tools the agent calls (which may run on another task, e.g. the MCP server).
//!
//! While the agent waits (human, permission, sub-agents), its slot goes back to the
//! scheduler; it is taken back, with priority, when the last wait ends.

use std::future::Future;

use tokio::sync::Mutex;

use crate::scheduler::{Permit, WaitReason, YieldedAgent};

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
}

impl AgentSlot {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn set(&self, permit: Permit) {
        let mut state = self.state.lock().await;
        state.permit = Some(permit);
        state.yielded = None;
    }

    /// Runs `fut` with the slot given back to the scheduler. Without a permit (not
    /// granted yet, or already released) it simply awaits `fut`.
    pub async fn wait<F: Future>(&self, reason: WaitReason, fut: F) -> F::Output {
        {
            let mut state = self.state.lock().await;
            if state.waits == 0
                && let Some(permit) = state.permit.take()
            {
                state.yielded = Some(permit.yield_slot(reason));
            }
            state.waits += 1;
        }
        let output = fut.await;
        {
            let mut state = self.state.lock().await;
            state.waits = state.waits.saturating_sub(1);
            if state.waits == 0
                && let Some(yielded) = state.yielded.take()
            {
                state.permit = Some(yielded.resume().await);
            }
        }
        output
    }

    /// The agent is done: its run leaves the scheduler.
    pub async fn release(&self) {
        let mut state = self.state.lock().await;
        state.permit = None;
        state.yielded = None;
    }
}
