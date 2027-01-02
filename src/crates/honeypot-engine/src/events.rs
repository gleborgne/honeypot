//! What the engine broadcasts to live subscribers (UI, API, WebSocket).
//!
//! Durable events are journaled first, then broadcast as [`EngineEvent::Journal`].
//! The text being written only ever travels through this channel, by paragraph: it never
//! reaches a journal.

use honeypot_config::model::PermissionPolicy;
use honeypot_core::{EventEnvelope, ExecutionEvent, ExecutionId, LearnScope, StepId};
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
    /// The paragraphs an agent just finished of the message it is writing (ephemeral, not
    /// journaled). `Engine::typed` gives all those of the message.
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
    /// A human answered "allow always" to a permission request: the rule applies to
    /// this agent (or every agent, project scope) for the rest of the execution. Not journaled (the decision itself
    /// is, as `PermissionAnswered`); the service may persist `rule` into the agent's
    /// or the project's `learned_permissions` (spec §5).
    PermissionLearned {
        execution: ExecutionId,
        step: StepId,
        /// Agent definition name (`dev`), not the run id.
        agent: String,
        /// Tool of the request (`Bash`, `Edit`…).
        tool: String,
        /// Learned rules, as a policy: only the categories touched are set. Empty
        /// when the tool fits no category (then `tool` itself is allowed).
        rule: PermissionPolicy,
        /// Where the human asked to remember it: the project or the agent.
        scope: LearnScope,
    },
}

impl EngineEvent {
    pub fn execution(&self) -> &ExecutionId {
        match self {
            Self::Journal { execution, .. }
            | Self::Delta { execution, .. }
            | Self::Notification { execution, .. }
            | Self::TaskProposed { execution, .. }
            | Self::PermissionLearned { execution, .. } => execution,
        }
    }
}
