//! Projects and the live counters of the header.

use honeypot_core::ProjectId;

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectSummary {
    pub id: ProjectId,
    /// Human name (`name` of `project.yaml`); empty when unknown (the id stands for it).
    pub name: String,
    pub repos: Vec<String>,
    /// The folders of the repositories on their machine, in the same order.
    pub folders: Vec<String>,
    pub active_tasks: usize,
}

impl ProjectSummary {
    /// What the screens show: the human name, else the id.
    pub fn label(&self) -> String {
        project_label(&self.id, &self.name)
    }
}

/// The human name of a project, or its id while the name is unknown.
pub fn project_label(id: &ProjectId, name: &str) -> String {
    if name.trim().is_empty() {
        id.to_string()
    } else {
        name.to_owned()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HarnessUsage {
    pub name: String,
    pub used: u32,
    pub total: u32,
}

/// Live numbers of the header.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Counters {
    /// Executions that work on their own.
    pub running: usize,
    /// Executions waiting for a harness slot.
    pub queued: usize,
    pub harnesses: Vec<HarnessUsage>,
}
