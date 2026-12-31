//! A task seen from outside: what a card, a preview or a phone needs to tell where it is,
//! without opening it.
//!
//! Facts and dates only, counted by HoneyPot from what the agents leave anyway. No sentence,
//! no translation, no guess: a fact nobody knows is absent. Every list is bounded.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Activity, WaitReason};
use crate::{AgentRunStatus, ExecutionId};

mod compute;
mod run;

pub use compute::count_points;
pub(in crate::projection) use compute::{live_in, newest_tests, written};
pub use run::RunGlance;

/// Longest sentence of an agent kept, in characters.
pub const SAID_CHARS: usize = 200;
/// Most agents listed; the others are only counted.
pub const MAX_GLANCE_AGENTS: usize = 8;
/// Most facts kept, the latest ones.
pub const MAX_FACTS: usize = 5;
/// Most points to do named.
pub const MAX_NEXT_POINTS: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskGlance {
    /// The agent that stands for the task: the chief when it works, else its child at work.
    pub lead: Option<LeadAgent>,
    /// The last full sentence an agent wrote.
    pub said: Option<Said>,
    /// What the lead does now.
    pub action: Option<GlanceAction>,
    /// The last tests somebody ran.
    pub tests: Option<TestResult>,
    /// The active plan first. Never added up: each has its own meaning.
    pub plans: Vec<PlanCount>,
    pub points: PointCount,
    pub files: Option<FileCount>,
    /// Agents at work, the ones that wait included.
    pub agents: Vec<GlanceAgent>,
    pub more_agents: usize,
    /// Latest first.
    pub facts: Vec<GlanceFact>,
    pub questions: OpenQuestions,
    /// How many agents the team offered for the plan has, while the human said neither yes nor no.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub team_offered: Option<u32>,
    /// The main branch that already has all the work of the task, as Git says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub landed: Option<String>,
    /// Latest completed agent turn, including work resumed during review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_agent_end: Option<Timestamp>,
    /// An agent went back to work once the run that says where the task stands was finished: only
    /// the human says that the task is over again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed_at: Option<Timestamp>,
}

/// What the documents of the task ask in their last version and nobody answered. A question that
/// an agent also asks in its conversation is a request, counted with the requests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenQuestions {
    pub count: u32,
    /// The oldest one.
    pub first: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadAgent {
    pub execution: ExecutionId,
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub text: String,
    pub execution: ExecutionId,
    pub agent: String,
    #[serde(default)]
    pub label: Option<String>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlanceAction {
    pub tool: String,
    pub activity: Activity,
    /// The file, the command, the check…: its first line, shortened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// What the agent says the command is for, when it says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    pub started_at: Timestamp,
}

/// How HoneyPot knows that a command is a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestSource {
    /// A check of the project, run by HoneyPot or by the agent.
    Declared,
    /// One of the few test commands everybody knows.
    Recognised,
}

/// Read by `crate::checks`, which takes the arguments out of the commands of older journals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestResult {
    pub passed: bool,
    /// How many tests ran, when the command says it.
    pub count: Option<u32>,
    pub failed: Option<u32>,
    /// The name of the check, else the program and what it is asked to do.
    pub name: Option<String>,
    pub at: Timestamp,
    pub source: TestSource,
    /// Files written after it by any agent of the task: above 0, the result is old.
    pub changes_since: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanKind {
    Plan,
    Audit,
    Report,
    /// The to-do list of one agent.
    Agent,
    /// The steps of the running recipe.
    Recipe,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanCount {
    pub kind: PlanKind,
    /// The document or the agent it belongs to.
    #[serde(default)]
    pub owner: Option<String>,
    /// What the screens call that agent.
    #[serde(default)]
    pub owner_label: Option<String>,
    pub done: u32,
    pub doing: u32,
    pub total: u32,
    /// Those added after its first version; 0 again when it is replaced.
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub current: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PointCount {
    /// Available, to be done again, or sent and not read yet.
    pub todo: u32,
    pub doing: u32,
    /// Handled by an agent, not judged by the human yet.
    pub to_check: u32,
    /// Checked or dropped: nothing left to do.
    pub closed: u32,
    /// The first ones to do.
    pub next: Vec<NextPoint>,
}

impl PointCount {
    pub fn total(&self) -> u32 {
        self.todo + self.doing + self.to_check + self.closed
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextPoint {
    pub id: u64,
    /// What the human calls it ([`super::TaskPoint::number`]). `id` is the number of an event,
    /// for the API only.
    pub number: u32,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCount {
    pub count: u32,
    /// Counted with Git. Else it is what the agents said they wrote: "at least".
    pub exact: bool,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlanceAgent {
    pub execution: ExecutionId,
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
    pub status: AgentRunStatus,
    #[serde(default)]
    pub wait: Option<WaitReason>,
    /// The agents or the task it waits for, when known.
    #[serde(default)]
    pub wait_for: Vec<String>,
    #[serde(default)]
    pub action: Option<GlanceAction>,
    /// When its status or its action began.
    #[serde(default)]
    pub since: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlanceFact {
    pub at: Timestamp,
    #[serde(flatten)]
    pub kind: FactKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FactKind {
    TestsPassed {
        #[serde(default)]
        count: Option<u32>,
    },
    TestsFailed {
        #[serde(default)]
        failed: Option<u32>,
    },
    PointDone {
        number: u32,
        text: String,
    },
    DocumentPublished {
        name: String,
        title: String,
    },
    StepDone {
        text: String,
    },
    /// Written by a newer service.
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests;
