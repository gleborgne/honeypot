//! The versions of the code this service showed for a task. A client gives one back to say what
//! the human had before them, or to compare it: any other object of the repository, such as the
//! commit of another branch, is none of its business.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use honeypot_core::projection::TaskRecord;
use honeypot_core::review_guide::{RequestCode, ReviewGuide};
use honeypot_core::{ExecutionId, TaskId};
use honeypot_workspace::point_marks::trees_of;

use crate::core::{Core, lock};

/// By task, the trees and commits shown since the service started.
#[derive(Default)]
pub struct Issued(Mutex<HashMap<TaskId, HashSet<String>>>);

/// The tree of each repository in `revision`. Empty: it is not a revision.
fn trees(revision: &str) -> Vec<String> {
    trees_of(revision, revision.split('+').count())
}

impl Issued {
    fn note(&self, task: &TaskId, ids: impl IntoIterator<Item = String>) {
        lock(&self.0).entry(task.clone()).or_default().extend(ids);
    }

    /// The task is gone.
    pub fn forget(&self, task: &TaskId) {
        lock(&self.0).remove(task);
    }

    pub fn note_revision(&self, task: &TaskId, revision: &str) {
        self.note(task, trees(revision));
    }

    /// `now`: the content of each repository, as the guide compared it.
    pub(super) fn note_guide(&self, task: &TaskId, guide: &ReviewGuide, now: &[String]) {
        let codes = guide.requests.iter();
        let codes = codes.flat_map(|r| r.repos.iter().chain(r.since_agreed.iter().flatten()));
        let ends = |code: &RequestCode| [code.from.clone(), code.to.clone()];
        let ids = codes.flat_map(ends).flatten();
        self.note(task, ids.chain(now.iter().cloned()));
    }
}

/// Whether every tree of `revision` was shown for this task: since the start, or before it when
/// the journals say so.
pub(in crate::api) fn knows_revision(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    revision: &str,
) -> bool {
    let trees = trees(revision);
    !trees.is_empty() && trees.iter().all(|tree| knows(core, task, record, tree))
}

/// The same for one tree or commit.
pub(super) fn knows(core: &Core, task: &TaskId, record: &TaskRecord, id: &str) -> bool {
    let now = lock(&core.issued.0);
    if now.get(task).is_some_and(|ids| ids.contains(id)) {
        return true;
    }
    drop(now);
    let holds = |revision: &str| trees(revision).iter().any(|tree| tree == id);
    let rounds = record.points.iter().flat_map(|p| &p.rounds);
    let mut opinions = rounds.filter_map(|round| round.opinion.as_ref()?.seen.as_deref());
    if opinions.any(holds) {
        return true;
    }
    let reviewed = |run: &ExecutionId| {
        let saw = core.read_exec(run, |state| state.gates.last_review.clone()?.saw.code);
        saw.flatten().is_some_and(|code| holds(&code))
    };
    record.executions.iter().any(|e| reviewed(&e.execution))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_shown_for_the_task_is_known() {
        let (a, b, c) = ("a".repeat(40), "b".repeat(40), "c".repeat(40));
        let (ours, other) = (TaskId::from("t1"), TaskId::from("t2"));
        let issued = Issued::default();
        issued.note_revision(&ours, &format!("{a}.{c}+{b}.none"));
        let has = |task: &TaskId, id: &str| {
            let all = lock(&issued.0);
            all.get(task).is_some_and(|ids| ids.contains(id))
        };
        assert!(has(&ours, &a) && has(&ours, &b));
        // The commit is there for the comparison of two revisions only.
        assert!(!has(&ours, &c));
        assert!(!has(&other, &a));
        issued.note_revision(&other, "opened");
        assert!(!has(&other, "opened"));
        issued.forget(&ours);
        assert!(!has(&ours, &a));
    }
}
