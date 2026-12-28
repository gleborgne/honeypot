//! What waits for the human, and the answers sent back.

/// What shows that an agent goes in circles, and one of its tries, as the service sends them.
pub use honeypot_core::{CirclesCause, StallAttempt};
use honeypot_core::{ExecutionId, ProjectId, RequestId, StepId, TaskId};
use jiff::{SignedDuration, Timestamp};

use crate::review::VerdictView;
use crate::review_code::ReviewWords;

#[derive(Debug, Clone, PartialEq)]
pub enum DecisionBody {
    Permission {
        agent: String,
        command: String,
        reason: String,
        /// The tool the agent asked for (`Bash`, `Edit`…), as the service sent it.
        tool: String,
        /// The tool input, as the service sent it (`Null` when absent).
        input: serde_json::Value,
    },
    Question {
        text: String,
        options: Vec<String>,
    },
    PlanReview {
        plan_file: String,
        author: String,
        title: String,
        steps: Vec<String>,
        criteria: Vec<String>,
    },
    DiffReview {
        summary: String,
        files: u32,
        /// Approving it ends the run: the task can be closed right after.
        last_step: bool,
        /// Git found no changed file: there is a result to read, and no code to review.
        unchanged: bool,
        /// What the reviewer agent said about this work; `None` when no agent did.
        verdict: Option<VerdictView>,
    },
    StepFailure {
        agent: Option<String>,
        error: String,
    },
    /// A task an agent proposed (`propose_task`); `Decision::id` is the proposal id.
    TaskProposal {
        title: String,
        description: String,
        criteria: Vec<String>,
        proposed_by: String,
    },
    /// A stall rule fired on a running execution (`alerts` of the inbox, spec §17). Its id is
    /// the alert id; the human reads it, acts elsewhere, or dismisses it.
    StuckAlert {
        rule: StallRule,
        /// The agent the human can message, when the service knows which one.
        agent: Option<String>,
        details: StallDetails,
    },
}

/// The stall rules without an LLM (spec §17, "Règles de blocage").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StallRule {
    /// A running agent did nothing for a while, and nothing known explains it.
    NoProgress,
    /// A tool of an agent has run for a while. It may be fine.
    LongAction,
    /// The same tool or command error again and again in one step.
    RepeatedError,
    /// A loop starts its last allowed turn without an `approved` verdict.
    LoopNearMax,
    /// An agent works and gets nowhere: the same check fails, the same file is written again…
    GoesInCircles,
}

/// What the rule saw; only the keys of the rule are set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StallDetails {
    pub minutes: Option<u32>,
    /// The tool that runs and what it acts on.
    pub action: Option<String>,
    pub count: Option<u32>,
    pub error: Option<String>,
    pub iteration: Option<u32>,
    pub max_iterations: Option<u32>,
    /// `GoesInCircles`: what shows it. `None` for a cause a newer service invented.
    pub cause: Option<CirclesCause>,
    /// `GoesInCircles`: the last tries, oldest first. `count` says how many there were.
    pub attempts: Vec<StallAttempt>,
    /// `GoesInCircles`: the check or the file.
    pub subject: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub id: RequestId,
    pub execution: ExecutionId,
    /// Task the request belongs to (empty when the service could not tell).
    pub task: TaskId,
    pub task_title: String,
    pub project: ProjectId,
    /// Name of the project, empty when the service does not know it.
    pub project_name: String,
    pub step: StepId,
    pub minutes_ago: u32,
    /// The very moment of the request. `None`: only the minutes above are known (mock data).
    pub asked_at: Option<Timestamp>,
    pub body: DecisionBody,
    /// The decision waits for longer than the human-wait threshold (`stall_alerts`).
    pub overdue: bool,
    /// The concierge tries to answer it until then; the human may answer anyway.
    pub concierge_until: Option<Timestamp>,
    /// A review held while an agent works again on what there is to review.
    pub agent_at_work: bool,
}

impl Decision {
    /// When it was asked. The minutes alone would call a request of the last minute newer than
    /// a mark put just after it.
    pub fn asked(&self, now: Timestamp) -> Timestamp {
        self.asked_at
            .unwrap_or_else(|| now - SignedDuration::from_mins(i64::from(self.minutes_ago)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionScope {
    Once,
    /// Remembered for every agent of the project.
    Project,
    /// Remembered for this agent, in every project.
    Agent,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Allow(PermissionScope),
    /// Allow, and remember it for every file of this folder.
    AllowFolder(PermissionScope, String),
    Deny,
    Reply(String),
    PauseTask,
    Approve,
    RequestChanges,
    Retry,
    Skip,
    Abort,
    /// Accept a task proposal (with the edits of the human) and create the task.
    AcceptProposal(ProposalEdits),
    DismissProposal,
}

/// What the human wrote in the proposal before accepting it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProposalEdits {
    pub title: String,
    pub description: String,
    pub criteria: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnswerRequest {
    pub answer: Answer,
    pub comment: Option<String>,
    pub words: ReviewWords,
}

impl From<Answer> for AnswerRequest {
    fn from(answer: Answer) -> Self {
        Self {
            answer,
            comment: None,
            words: ReviewWords::default(),
        }
    }
}
