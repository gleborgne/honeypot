//! The review screen: criteria, the reviewer's verdict and the worktrees.

use super::*;
use honeypot_core::{ExecutionId, ProjectId, StepId, TaskId};

#[derive(Debug, Clone, PartialEq)]
pub enum Proof {
    VerifiedBy(String),
    AutoTest(String),
    /// The reviewer found the criterion not met.
    NotMet(String),
    ToVerify,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CriterionView {
    pub text: String,
    pub proof: Proof,
    pub checked: bool,
    /// What the reviewer said about it.
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerdictKind {
    Approved,
    ChangesRequested,
}

/// The reviewer's `verdict` artifact (`submit_verdict`).
#[derive(Debug, Clone, PartialEq)]
pub struct VerdictView {
    pub kind: VerdictKind,
    pub agent: String,
    /// What blocks, one sentence each.
    pub points: Vec<String>,
    pub criteria: Vec<CriterionView>,
}

/// A directory the agents worked in, for "Open in IDE / terminal".
#[derive(Debug, Clone, PartialEq)]
pub struct Worktree {
    pub repo: String,
    pub branch: Option<String>,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReviewView {
    pub task: TaskId,
    pub execution: ExecutionId,
    pub project: ProjectId,
    pub title: String,
    pub step: StepId,
    pub step_index: usize,
    pub steps_total: usize,
    /// Raw `summary.md`.
    pub summary_md: String,
    /// The reviewer's verdict; `None` when no agent submitted one (nothing is invented then).
    pub verdict: Option<VerdictView>,
    /// Criteria of the task; when a verdict exists they carry its answers.
    pub criteria: Vec<CriterionView>,
    pub worktrees: Vec<Worktree>,
    /// The save "Reject and roll back" goes back to (the latest checkpoint), if any.
    pub rollback: Option<Checkpoint>,
    pub diff: DiffData,
    /// Read before `diff`: an edit made in between is refused rather than missed.
    pub code: ReviewCode,
}
