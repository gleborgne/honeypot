//! What happens to the review of a task by an agent, in the journal of the task.

use serde::{Deserialize, Serialize};

use crate::agent_review::{
    Remark, RemarkOutcome, ReviewFailure, ReviewOpinion, ReviewScope, ReviewedCriterion,
};
use crate::roles::{RoleFallback, RoleModel};
use crate::{ExecutionId, ProjectId, RequestId, TokenUsage};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentReviewEvent {
    /// The run of the reviewer; for [`AgentReviewChange::Asked`], the run to review.
    pub execution: ExecutionId,
    pub change: AgentReviewChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentReviewChange {
    /// The human asked for it at the launch: it starts once, when the work is ready.
    Asked,
    /// Written before the run starts.
    Started(Box<ReviewStarted>),
    Done(Box<ReviewDone>),
    Failed {
        reason: ReviewFailure,
    },
    Stopped,
    /// What the human decided of some remarks.
    Handled {
        remarks: Vec<DecidedRemark>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewStarted {
    pub project: ProjectId,
    pub reviewed: ExecutionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<RequestId>,
    pub scope: ReviewScope,
    pub agent: RoleModel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<RoleFallback>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
    /// It reads the same work as this run, and their remarks make one review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beside: Option<ExecutionId>,
    /// What the human asked to look at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewDone {
    pub opinion: ReviewOpinion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub remarks: Vec<Remark>,
    #[serde(default)]
    pub criteria: Vec<ReviewedCriterion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<TokenUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecidedRemark {
    pub id: u32,
    pub outcome: RemarkOutcome,
}
