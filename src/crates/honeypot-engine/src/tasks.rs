//! What the agents do with the tasks themselves: create one, read them, leave a note in one,
//! and read the settings.
//!
//! The service keeps the tasks and the settings: it implements [`TaskHost`]. An agent reaches
//! its own task and those that share a project with it, and nothing else. A free chat has no
//! task: it reaches those of its project.

use honeypot_core::{ChatId, ProjectId, TaskId};
use serde_json::Value;

use crate::documents::DocumentCaller;
use crate::tools::ToolError;

/// A task an agent creates. Nothing starts: it waits for the human in "To do".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskDraft {
    pub title: String,
    pub description: String,
    pub success_criteria: Vec<String>,
    /// One of the projects of the caller's task. Absent: the same projects.
    pub project: Option<String>,
}

/// The free chat that calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatCaller {
    pub chat: ChatId,
    pub project: ProjectId,
}

/// Who proposes a fact to remember.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryCaller {
    pub project: ProjectId,
    /// Name of the agent, as the user reads it.
    pub author: String,
    /// `None`: a conversation.
    pub task: Option<TaskId>,
}

/// What a free chat does with the tasks of its project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatTaskCall {
    Create(TaskDraft),
    List {
        closed: bool,
    },
    Read {
        task: String,
    },
    /// Adds a point, which waits for the user to send it.
    AddPoint {
        task: String,
        text: String,
    },
    ProposeMemory {
        fact: String,
    },
    SearchMemory {
        query: String,
    },
}

/// Implemented by the service, injected with `Engine::set_task_host`.
///
/// `task` is the id of a task, or its title when only one open task has it.
pub trait TaskHost: Send + Sync {
    fn create(&self, by: &DocumentCaller, draft: TaskDraft) -> Result<TaskId, ToolError>;

    /// The open tasks the caller reaches, or the closed ones.
    fn list(&self, by: &DocumentCaller, closed: bool) -> Result<Value, ToolError>;

    /// `None`: the task of the caller.
    fn read(&self, by: &DocumentCaller, task: Option<&str>) -> Result<Value, ToolError>;

    /// Leaves a signed note in a task. Returns the id of the task.
    fn note(
        &self,
        by: &DocumentCaller,
        task: &str,
        topic: &str,
        text: &str,
    ) -> Result<TaskId, ToolError>;

    /// The settings of the machine and of the projects of the task, without any secret.
    fn settings(&self, by: &DocumentCaller) -> Result<Value, ToolError>;

    /// The call of a free chat. It may wait for the task to be free: never call it on a thread
    /// that runs async code.
    fn for_chat(&self, by: &ChatCaller, call: ChatTaskCall) -> Result<Value, ToolError>;

    /// Proposes a fact to remember: the user keeps it or not (spec §11).
    fn propose_memory(&self, by: &MemoryCaller, fact: &str) -> Result<Value, ToolError>;

    /// The facts the user keeps that hold every word of `query`.
    fn search_memory(&self, project: &ProjectId, query: &str) -> Result<Value, ToolError>;

    /// What a new agent reads of the memory of the project. Empty: nothing.
    fn memory_index(&self, project: &ProjectId) -> String;

    /// Whether the agents of the task `from` may write to those of the task `to`.
    fn reaches(&self, from: &TaskId, to: &TaskId) -> bool;
}
