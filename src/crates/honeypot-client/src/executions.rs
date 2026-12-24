//! An execution as the cockpit shows it: steps, lanes, checkpoints, log and diff.

use super::*;
use honeypot_core::{ExecutionId, ExecutionStatus, StepId, StepState, TaskId};
use jiff::Timestamp;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Agent,
    Supervised,
    HumanGate,
    Action,
    Loop,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepView {
    pub id: StepId,
    pub kind: StepKind,
    pub state: StepState,
    /// Technical detail, shown under the step name (agent names, durations...).
    pub detail: String,
    /// When its current run started; `None` while it never ran.
    pub started_at: Option<Timestamp>,
    /// When it ended; `None` while it runs, waits or never ran.
    pub ended_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Read,
    Write,
    Command,
    Mcp,
    Idle,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LaneStatus {
    WaitingFor(String),
    Writing,
    RunningTests,
    Finished,
    #[allow(dead_code)] // sent by the service for agents that only read
    Reading,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LaneView {
    pub name: String,
    pub harness: String,
    /// Colored blocks with a relative width.
    pub blocks: Vec<(BlockKind, u8)>,
    pub status: LaneStatus,
    /// When the agent last did something (message, tool call, output); `None` when unknown.
    pub last_activity: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CheckpointLabel {
    AfterStep(StepId),
    /// Taken before the step started (what the service records): going back runs it again.
    BeforeStep(StepId),
    AgentFinished(String),
    TestsGreen,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Checkpoint {
    pub id: String,
    pub label: CheckpointLabel,
    pub minutes_ago: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Producer {
    You,
    Agent(String),
    Engine,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactRef {
    pub name: String,
    pub produced_by: Producer,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NextDecision {
    pub step: StepId,
    pub in_minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiffStats {
    pub files: u32,
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExecutionView {
    pub id: ExecutionId,
    pub task: TaskId,
    pub orchestration: String,
    pub status: ExecutionStatus,
    pub mode: WorkMode,
    pub branch: Option<String>,
    pub repos: Vec<String>,
    pub minutes: u32,
    pub steps: Vec<StepView>,
    /// Index of the current step in `steps`.
    pub current_step: usize,
    pub lanes: Vec<LaneView>,
    pub checkpoints: Vec<Checkpoint>,
    pub artifacts: Vec<ArtifactRef>,
    pub next_decision: Option<NextDecision>,
    pub diff_stats: DiffStats,
    /// Why it failed, was interrupted or paused (the service's text).
    pub reason: Option<String>,
    /// The directories the agents work in (worktrees or repositories), for "Open in my IDE".
    pub workdirs: Vec<String>,
    /// Minutes since it entered its status (`None` when unknown).
    pub status_minutes: Option<u32>,
    /// Who works on each step (step id), with which harness and model.
    pub step_agents: BTreeMap<String, Vec<StepAgent>>,
    /// Its agents waiting for a slot, and why.
    pub queue: Vec<QueuedStep>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogKind {
    Read,
    Write,
    Command,
    Mcp,
    You,
    /// A complete message of an agent.
    Message,
    /// A step or status change reported by the engine.
    #[default]
    Event,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LogEntry {
    /// `HH:MM`.
    pub time: String,
    pub kind: LogKind,
    pub text: String,
    /// The step the line belongs to, when the event names one.
    pub step: Option<String>,
    /// The agent that acted, when the event names one.
    pub agent: Option<String>,
    /// What the line means, for the activity summary.
    pub fact: LogFact,
}

impl LogEntry {
    /// A failed tool call or an agent error.
    pub fn is_error(&self) -> bool {
        matches!(self.fact, LogFact::Error | LogFact::StepFailed)
            || matches!(self.fact, LogFact::Tests { failed, .. } if failed > 0)
    }
}

/// What a log line means, beyond its text: the facts the activity summary counts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LogFact {
    #[default]
    None,
    /// A file written or edited (its path).
    Wrote(String),
    /// A shell command (its text).
    Ran(String),
    /// A test run's counts, read from a command's output.
    Tests {
        passed: u32,
        failed: u32,
    },
    /// The agent asked a permission.
    Permission,
    /// The step asked the human a question.
    Question,
    /// The step asked for a review (relecture).
    Review,
    /// A failed tool call or an agent error.
    Error,
    /// An artifact written (its name).
    Artifact(String),
    /// A checkpoint created.
    Checkpoint,
    /// The human answered a decision.
    Answered,
    /// The human sent a message to an agent.
    Instruction,
    /// A complete agent message.
    Message,
    StepSucceeded,
    StepFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
    Hunk,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DiffFile {
    /// Its repository; empty when the run has only one.
    pub repo: String,
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiffData {
    pub files: Vec<DiffFile>,
}

/// An action on a running execution (cockpit header and checkpoints).
#[derive(Debug, Clone, PartialEq)]
pub enum ControlAction {
    Pause,
    Resume,
    /// Cancels the step running now: it fails and follows its `on_error`.
    CancelStep,
}
