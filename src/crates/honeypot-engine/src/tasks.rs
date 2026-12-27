//! What the agents do with the tasks themselves: create one, read them, leave a note in one,
//! and read the settings.
//!
//! The service keeps the tasks and the settings: it implements [`TaskHost`]. An agent reaches
//! its own task and those that share a project with it, and nothing else.

use honeypot_core::TaskId;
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

    /// Whether the agents of the task `from` may write to those of the task `to`.
    fn reaches(&self, from: &TaskId, to: &TaskId) -> bool;
}
