//! Tasks: the kanban card, what the forms fill, closed tasks and their release report.

use super::*;
use honeypot_core::{ExecutionId, ExecutionStatus, ProjectId, TaskId};
use jiff::Timestamp;

/// A small tag on a kanban card. The wording (FR/EN) is chosen by the view model.
#[derive(Debug, Clone, PartialEq)]
pub enum Badge {
    BlockedBy(usize),
    /// The planned launch instant; the view model words it ("tomorrow 9:00").
    Scheduled(jiff::Timestamp),
    Agents(u32),
    Minutes(u32),
    InReviewStep,
    PermissionAsked,
    PlanToValidate,
    Question,
    StepFailed,
    Files(u32),
    PullRequest {
        number: u32,
        merged: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskCard {
    pub id: TaskId,
    pub project: ProjectId,
    /// Human name of the project; empty when unknown (the id stands for it).
    pub project_name: String,
    pub title: String,
    pub orchestration: String,
    /// Status of the latest execution; `None` = never started (column `Todo`).
    pub status: Option<ExecutionStatus>,
    pub steps_total: usize,
    pub steps_done: usize,
    /// Index of the next step that waits for the human, if any.
    pub human_step: Option<usize>,
    /// Name of the step currently running (cockpit task list meta).
    pub current_step: Option<String>,
    pub minutes: Option<u32>,
    pub badges: Vec<Badge>,
    pub ticket: Option<String>,
    pub depends_on: Vec<TaskId>,
    /// Name of the task it waits for (display only).
    pub depends_on_title: Option<String>,
    /// Times and reasons of the latest execution (the Board).
    pub activity: TaskActivity,
}

/// What the Board tells about a task's latest execution, besides its status.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TaskActivity {
    /// The latest execution, when the task has run (resume it from a list).
    pub execution: Option<ExecutionId>,
    /// 1-based position of the current step in the orchestration.
    pub step_number: Option<usize>,
    /// When the current step started.
    pub step_started_at: Option<Timestamp>,
    /// Time of the execution's latest journal event (the agents' last sign of life).
    pub last_event_at: Option<Timestamp>,
    /// When the execution started.
    pub started_at: Option<Timestamp>,
    /// Why the execution failed, stopped or paused (the service's text, user content).
    pub reason: Option<String>,
    /// The harness or quota the execution waits for, when it waits for a slot.
    pub waiting_slot: Option<String>,
}

impl TaskCard {
    /// The project as the screens show it: its human name, else its id.
    pub fn project_label(&self) -> String {
        project_label(&self.project, &self.project_name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum WorkMode {
    #[default]
    Worktree,
    CurrentBranch,
}

/// What the edit form shows of an existing task.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskFields {
    pub project: ProjectId,
    pub title: String,
    pub description: String,
    pub criteria: Vec<String>,
    pub depends_on: Option<TaskId>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LaunchOptions {
    pub points: Vec<u64>,
    pub orchestration: String,
    pub mode: WorkMode,
    pub repos: Vec<String>,
    /// Another model and effort for this run, when one agent does the work; `None`: its own.
    pub engine: Option<EngineChoice>,
    /// The human chose to end this run at a review, before steps certain to fail.
    pub end: Option<honeypot_core::LaunchEnd>,
    /// On another machine: the online commit each repository starts from. One that is not listed
    /// starts from what its copy there has.
    pub code: Vec<honeypot_core::CodeStart>,
    /// Another agent reviews the work once it is ready. Kept for the next launch of the project;
    /// `None`: not asked, and nothing is kept.
    pub agent_review: Option<bool>,
    /// The first words of a conversation with one more agent. It starts from the latest work of the
    /// task: `mode`, `repos` and `code` do not count.
    pub chat: Option<String>,
}

/// The model and the effort of an agent; `None` is the default of its harness.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize)]
pub struct EngineChoice {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<honeypot_core::HarnessKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permissions: Option<honeypot_config::model::PermissionPolicy>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// A closed task (§8): out of the Board and the task lists, it can be reopened.
#[derive(Debug, Clone, PartialEq)]
pub struct ClosedTask {
    pub id: TaskId,
    pub project: ProjectId,
    pub title: String,
    pub closed_at: Option<jiff::Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseOutcome {
    Freed,
    Kept,
    Failed,
}

/// One line of the report of a closed task: a worktree, the checkpoints, a branch or a session
/// folder of one execution, freed, kept (with the reason) or not freed (with the error).
/// `kind` and `reason` are the service's codes, translated by the screen.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ReleasedLine {
    pub kind: String,
    #[serde(default)]
    pub repo: Option<String>,
    pub target: String,
    pub outcome: ReleaseOutcome,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}
