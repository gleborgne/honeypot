//! What a run asks the human, and the answer (spec §8).

use serde::{Deserialize, Serialize};

use crate::{ExecutionStatus, StepId};

/// Why an execution waits for a human (§8, kanban mapping).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanRequestKind {
    /// `human_gate` of type `review`: the card goes to "To review".
    Review,
    /// `human_gate` of type `question`.
    Question,
    /// The agent called the `ask_human` tool.
    AskHuman,
    /// A question of a former workstream (`ask_parent`). No longer written.
    AskParent,
    /// A loop reached its maximum number of iterations.
    LoopMax,
    /// A step failed: retry, skip or abort?
    StepFailure,
}

impl HumanRequestKind {
    /// Execution status while a request of this kind is pending.
    pub fn waiting_status(self) -> ExecutionStatus {
        match self {
            Self::Review => ExecutionStatus::WaitingReview,
            Self::Question
            | Self::AskHuman
            | Self::AskParent
            | Self::LoopMax
            | Self::StepFailure => ExecutionStatus::WaitingAnswer,
        }
    }
}

/// Where the concierge read an answer it gave for the human. HoneyPot checked that `quote`
/// is really there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerSource {
    pub from: SourceKind,
    /// The document, for [`SourceKind::Document`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    pub quote: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// The description of the task or its success criteria.
    Description,
    Document,
    /// What the human wrote before: messages and answers.
    Human,
}

/// Human answer to a [`ExecutionEvent::HumanRequested`](super::ExecutionEvent::HumanRequested).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HumanAnswer {
    /// Review approved.
    Approve {
        #[serde(default)]
        comment: Option<String>,
    },
    /// Review rejected: the feedback goes to `human_feedback.md` (`on_reject`).
    Reject { feedback: String },
    /// Free-text answer to a question.
    Reply { text: String },
    /// Run the step (or loop) again.
    Retry,
    /// Skip the step and continue.
    Skip,
    /// Stop the execution.
    Abort,
}

/// When a human message reaches the agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageDelivery {
    /// Sent to the session at once (between turns, or mid-turn when the harness takes it).
    #[default]
    Immediate,
    /// The harness cannot take input during a turn: sent when the running turn ends.
    NextTurn,
}

/// What the human may answer to the turn an agent just ended, as its harness guesses it. A
/// message, or another turn, makes it old.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplySuggested {
    pub step: StepId,
    pub agent: String,
    pub text: String,
}
