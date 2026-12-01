//! What the engine broadcasts to live subscribers (UI, API, WebSocket).
//!
//! Durable events are journaled first, then broadcast as [`EngineEvent::Journal`].
//! Streaming deltas only ever travel through this channel: they never reach a journal.

use honeypot_core::{EventEnvelope, ExecutionEvent, ExecutionId, StepId};
use serde::{Deserialize, Serialize};

use crate::tools::TaskProposal;

/// Capacity of the broadcast channel. A slow subscriber that lags behind loses
/// deltas, and catches up on durable events by reading the journal.
pub const EVENT_CHANNEL_CAPACITY: usize = 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineEvent {
    /// A durable event, already on disk.
    Journal {
        execution: ExecutionId,
        envelope: EventEnvelope<ExecutionEvent>,
    },
    /// A chunk of text being typed by an agent (ephemeral).
    Delta {
        execution: ExecutionId,
        step: StepId,
        agent: String,
        text: String,
    },
    /// A `notify` action step.
    Notification {
        execution: ExecutionId,
        step: StepId,
        message: String,
    },
    /// An agent proposed a task (`propose_task`): it goes to the inbox.
    TaskProposed {
        execution: ExecutionId,
        proposal: TaskProposal,
    },
}

impl EngineEvent {
    pub fn execution(&self) -> &ExecutionId {
        match self {
            Self::Journal { execution, .. }
            | Self::Delta { execution, .. }
            | Self::Notification { execution, .. }
            | Self::TaskProposed { execution, .. } => execution,
        }
    }
}
