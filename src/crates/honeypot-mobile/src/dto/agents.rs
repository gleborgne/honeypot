//! The agents of a task: who works, who waits, who is over, and the work of one of them.

use serde::Serialize;
use ts_rs::TS;

use super::{CirclesView, ThreadView};

/// Where an agent is: `#/tasks/<id>/agents/<execution>/<agent>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct AgentPlace {
    pub execution: String,
    pub agent: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum CrewKind {
    Working,
    Waiting,
    Over,
}

/// The agents of a task that are at the same point.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct CrewSection {
    pub kind: CrewKind,
    /// "At work".
    pub title: String,
    pub agents: Vec<CrewRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum CrewState {
    /// Waits for the human.
    Asks,
    Working,
    Asleep,
    Queued,
    Done,
    Failed,
    /// Its run was stopped while it worked.
    Cut,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct CrewRow {
    /// `null`: the one that reads the work of the others. It opens `#/tasks/<id>/review`.
    pub place: Option<AgentPlace>,
    pub name: String,
    pub state: CrewState,
    /// What it does or waits for; empty when there is nothing to say.
    pub line: String,
    /// "2 min"; may be empty.
    pub when: String,
    /// The alert "goes in circles" is about this one.
    pub circles: bool,
}

/// `GET /api/tasks/{id}/agents/{execution}/{agent}`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AgentPageView {
    pub agent: CrewRow,
    /// Every agent of the task that has a page, this one too: those at work first.
    pub crew: Vec<CrewRow>,
    /// The alert about this agent.
    pub circles: Option<CirclesView>,
    pub thread: ThreadView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ToolKind {
    Read,
    Search,
    Write,
    Run,
    Web,
    Use,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ToolState {
    /// It runs, or its turn was cut.
    Pending,
    Done,
    Failed,
}

/// One action of an agent, without its output.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ToolView {
    pub kind: ToolKind,
    /// "Runs".
    pub verb: String,
    /// "npm test".
    pub what: String,
    /// "4 s", "96 lines".
    pub note: Option<String>,
    pub state: ToolState,
}
