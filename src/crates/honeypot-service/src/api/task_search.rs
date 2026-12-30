//! What the app finds a task by, besides its title and its ticket: its branches, its documents.

use std::collections::BTreeSet;

use honeypot_core::projection::{
    TaskRecord, TaskState, changes_since, code_written, latest_report,
};
use honeypot_core::{DocumentRecord, TaskId};
use jiff::Timestamp;
use serde::Serialize;

use crate::core::{Core, TaskRuntime, lock};

#[derive(Debug, Serialize)]
pub struct DocumentName {
    pub version: u32,
    pub execution: Option<honeypot_core::ExecutionId>,
    pub conclusion: String,
    /// What `/tasks/{task}/documents/{name}` takes.
    pub name: String,
    pub title: String,
    /// When it was last published: its cards show it as new after the visit mark.
    pub published_at: Timestamp,
    /// Only for the report to read first: one at most in a task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<ReportBrief>,
}

/// What the Board says of the report to read first.
#[derive(Debug, Serialize)]
pub struct ReportBrief {
    /// The conclusion its author wrote.
    pub summary: String,
    /// The human has not opened its last version.
    pub unread: bool,
    /// The files of code written after it.
    pub changes_since: u32,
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

pub fn document_names(core: &Core, id: &TaskId, task: &TaskRuntime) -> Vec<DocumentName> {
    task.read(|state| {
        let report = report_of(core, state);
        let one = |(name, document): (&String, &DocumentRecord)| DocumentName {
            version: document.version,
            execution: document.updated_by.agent().map(|a| a.execution.clone()),
            conclusion: if matches!(
                document.kind,
                honeypot_core::DocumentKind::Audit | honeypot_core::DocumentKind::Report
            ) && report != Some(name)
            {
                document.summary.chars().take(500).collect()
            } else {
                String::new()
            },
            name: name.clone(),
            title: document.title.clone(),
            published_at: document.updated_at,
            report: (report == Some(name)).then(|| ReportBrief {
                summary: document.summary.clone(),
                unread: lock(&core.visit)
                    .visit()
                    .read_version(id, name)
                    .is_none_or(|read| read < document.version),
                changes_since: report_changes(core, state, document),
            }),
        };
        state.documents.iter().map(one).collect()
    })
}

/// The name of the report to read first.
pub fn report_of<'a>(core: &Core, state: &'a TaskState) -> Option<&'a str> {
    latest_report(state, |author| {
        let parent = core.read_exec(&author.execution, |run| {
            let agent = run.agents.get(&author.agent);
            agent.is_some_and(|agent| agent.parent.is_some())
        });
        parent.unwrap_or_default()
    })
}

/// How many files of code were written after the report.
pub fn report_changes(core: &Core, state: &TaskState, report: &DocumentRecord) -> u32 {
    changes_since(state, report, |run, since| {
        let files = core.read_exec(run, |state| {
            let after = code_written(state).filter(|(_, at)| *at > since);
            after.map(|(place, _)| place.clone()).collect()
        });
        files.unwrap_or_default()
    })
}
