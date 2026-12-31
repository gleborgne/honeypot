//! What the lists say of a task.

use honeypot_core::{ExecutionId, ItemCounts};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentsBrief {
    pub count: usize,
    /// The items of all of them.
    pub items: ItemCounts,
}

/// A document of a task, to find it and open it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentName {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub execution: Option<ExecutionId>,
    #[serde(default)]
    pub conclusion: String,
    /// What `/tasks/{task}/documents/{name}` takes.
    pub name: String,
    pub title: String,
    /// When it was last published: its cards show it as new after the visit mark (older services:
    /// nothing).
    #[serde(default)]
    pub published_at: Option<Timestamp>,
    /// Only for the report to read first: one at most in a task (older services: never said).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<ReportBrief>,
}

/// What the Board says of the report to read first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportBrief {
    /// The conclusion its author wrote.
    pub summary: String,
    /// The human has not opened its last version.
    pub unread: bool,
    /// The files of code written after it.
    pub changes_since: u32,
}

/// What an agent does now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doing {
    pub execution: ExecutionId,
    pub agent: String,
    pub text: String,
}

/// An agent that works in a worktree of the task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeAgent {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
}
