//! What the app finds a task by, besides its title and its ticket: its branches, its documents.

use std::collections::BTreeSet;

use honeypot_core::projection::TaskRecord;
use serde::Serialize;

use crate::core::{Core, TaskRuntime};

#[derive(Debug, Serialize)]
pub struct DocumentName {
    /// What `/tasks/{task}/documents/{name}` takes.
    pub name: String,
    pub title: String,
}

/// The branches the runs of the task worked on, also those of a closed task, whose worktrees are
/// gone. In alphabetical order. Read from the journals kept in memory: git is not asked.
pub fn branches(core: &Core, record: &TaskRecord) -> Vec<String> {
    let mut names = BTreeSet::new();
    for run in &record.executions {
        let Some(state) = core.exec_state(&run.execution) else {
            continue;
        };
        let own = state.workspace.into_iter().flat_map(|w| w.repos);
        names.extend(own.filter_map(|repo| repo.branch));
        let asked = state.worktrees.into_iter().flat_map(|w| w.repos);
        names.extend(asked.map(|repo| repo.branch));
    }
    names.into_iter().collect()
}

pub fn document_names(task: &TaskRuntime) -> Vec<DocumentName> {
    task.document_titles()
        .into_iter()
        .map(|(name, title)| DocumentName { name, title })
        .collect()
}
