//! The versions of the code this service showed for a task. A client gives one back to say what
//! the human had before them, or to compare it: any other object of the repository, such as the
//! commit of another branch, is none of its business.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use honeypot_core::projection::LastReview;
use honeypot_core::review_guide::{RequestCode, ReviewGuide};
use honeypot_core::{ExecutionId, TaskId};
use honeypot_workspace::point_marks::{code_between, trees_of};

use super::places_in_order;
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

/// Whether every tree of `revision` was shown for this task since the service started. The
/// journals prove nothing: they hold what the clients said. After a restart, the review is read
/// again first.
pub(in crate::api) fn knows_revision(core: &Core, task: &TaskId, revision: &str) -> bool {
    let trees = trees(revision);
    !trees.is_empty() && trees.iter().all(|tree| knows(core, task, tree))
}

/// The same for one tree or commit.
pub(super) fn knows(core: &Core, task: &TaskId, id: &str) -> bool {
    let shown = lock(&core.issued.0);
    shown.get(task).is_some_and(|ids| ids.contains(id))
}

/// The code the human had before them at a review of `run`: one this service showed, or the one
/// the engine kept when they answered. Beside another run in the same folder, the engine takes
/// the word of the client, and nothing is said of any other code. May read Git.
pub(super) fn seen_at(
    core: &Core,
    task: &TaskId,
    run: &ExecutionId,
    review: &LastReview,
) -> Option<String> {
    let said = review.saw.code.clone()?;
    if knows_revision(core, task, &said) {
        return Some(said);
    }
    let places = places_in_order(core, run)?;
    let trees = trees_of(&said, places.len());
    let kept = places.iter().zip(&trees).all(|(place, tree)| {
        let mark = review.repos.iter().find(|mark| mark.repo == place.repo);
        let from = mark.map(|mark| mark.git_ref.as_str());
        let since =
            from.map(|from| code_between(&place.workdir, &place.repo, Some(from), Some(tree)));
        matches!(since, Some(Ok(code)) if !code.gone && code.files.is_empty())
    });
    (kept && !trees.is_empty()).then_some(said)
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
