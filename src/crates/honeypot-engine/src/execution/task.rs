//! The task an execution works on, as its agents read it.

use honeypot_core::{RunOrigin, TaskId};
use serde::{Deserialize, Serialize};

use crate::runs::RunInput;

/// The task an execution works on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSpec {
    pub id: TaskId,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    /// What to know besides the statement, appended to `task.md`: the whole task, when the
    /// run only does a part of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Files copied into the execution's artifacts at start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<RunInput>,
    /// Set when the execution is resumed after a restart of the service: the runs its agents
    /// had started, to tell them where these stand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub started_runs: Vec<StartedRun>,
}

/// A run started by an agent, as described to this agent after a restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartedRun {
    /// The agent that started it (`lead-1`).
    pub agent: String,
    pub run: serde_json::Value,
}

impl TaskSpec {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: TaskId::new(),
            title: title.into(),
            description: String::new(),
            success_criteria: Vec::new(),
            context: None,
            inputs: Vec::new(),
            started_runs: Vec::new(),
        }
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn with_criteria<I, S>(mut self, criteria: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.success_criteria = criteria.into_iter().map(Into::into).collect();
        self
    }

    /// The statement of a run an agent started: what it asked for, with the whole task as
    /// context. The success criteria are those of the whole task, not of the part.
    pub fn part(mut self, origin: &RunOrigin) -> Self {
        let whole = self.to_markdown();
        let quoted: Vec<String> = whole
            .lines()
            .map(|line| format!("> {line}").trim_end().to_owned())
            .collect();
        self.context = Some(format!(
            "This run does one part of a larger task. Only do your part. The whole task:\n\n{}",
            quoted.join("\n")
        ));
        self.title = origin.title.clone();
        self.description = format!(
            "{}\n\nCommit your work on this branch before the end: the agent that started this \
             run ({}) merges the commits, and does not see the rest.",
            origin.prompt.trim_end(),
            origin.agent
        );
        self.success_criteria.clear();
        self
    }

    /// Content of the `task.md` virtual artifact.
    pub fn to_markdown(&self) -> String {
        self.to_markdown_with(false)
    }

    /// Like [`Self::to_markdown`]; `with_attachments` adds the line telling the agent
    /// that the files given with the task are in the `attachments/` folder.
    pub fn to_markdown_with(&self, with_attachments: bool) -> String {
        let mut out = format!("# {}\n", self.title);
        if !self.description.trim().is_empty() {
            out.push('\n');
            out.push_str(self.description.trim_end());
            out.push('\n');
        }
        if with_attachments {
            out.push('\n');
            out.push_str(crate::artifacts::TASK_ATTACHMENTS_NOTE);
            out.push('\n');
        }
        if !self.success_criteria.is_empty() {
            out.push_str("\n## Success criteria\n\n");
            for (i, c) in self.success_criteria.iter().enumerate() {
                out.push_str(&format!("{}. {c}\n", i + 1));
            }
        }
        if let Some(context) = self.context.as_deref().filter(|c| !c.trim().is_empty()) {
            out.push_str("\n## Context\n\n");
            out.push_str(context.trim_end());
            out.push('\n');
        }
        out
    }
}
