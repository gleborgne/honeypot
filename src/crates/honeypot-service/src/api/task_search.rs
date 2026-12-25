//! What the app finds a task by, besides its title and its ticket: its branches, its documents.

use std::collections::BTreeSet;

use honeypot_core::DocumentRecord;
use honeypot_core::projection::TaskRecord;
use jiff::Timestamp;
use serde::Serialize;

use crate::core::{Core, TaskRuntime};

#[derive(Debug, Serialize)]
pub struct DocumentName {
    /// What `/tasks/{task}/documents/{name}` takes.
    pub name: String,
    pub title: String,
    /// When it was last published: its cards show it as new after the visit mark.
    pub published_at: Timestamp,
}

/// The branches the runs of the task worked on, also those of a closed task, whose worktrees are
/// gone. In alphabetical order. Read from the journals kept in memory: git is not asked.
pub fn branches(core: &Core, record: &TaskRecord) -> Vec<String> {
    let mut names = BTreeSet::new();
    for run in &record.executions {
        let found = core.read_exec(&run.execution, |state| {
            let own = state.workspace.iter().flat_map(|w| &w.repos);
            let asked = state.worktrees.iter().flat_map(|w| &w.repos);
            let own = own.filter_map(|repo| repo.branch.clone());
            own.chain(asked.map(|repo| repo.branch.clone()))
                .collect::<Vec<String>>()
        });
        names.extend(found.into_iter().flatten());
    }
    names.into_iter().collect()
}

pub fn document_names(task: &TaskRuntime) -> Vec<DocumentName> {
    let one = |(name, document): (&String, &DocumentRecord)| DocumentName {
        name: name.clone(),
        title: document.title.clone(),
        published_at: document.updated_at,
    };
    task.read(|state| state.documents.iter().map(one).collect())
}
