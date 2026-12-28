//! The last copy of the work of a run whose worktree is gone: the snapshot of its latest gate,
//! when nothing else in the repository holds what it holds.

use std::collections::BTreeSet;

use honeypot_git::{GitError, Repo};

use crate::marks::gate_number;
use crate::release::KeepReason;

/// A snapshot to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LastCopy {
    /// Its name among the checkpoints of the run.
    pub name: String,
    pub git_ref: String,
    pub tree: String,
    /// Files that are committed nowhere.
    pub files: usize,
    pub reason: KeepReason,
}

/// `branch`: that of the run, which stays as long as its commits are merged nowhere.
pub(crate) fn last_copy(
    source: &Repo,
    execution: &str,
    branch: &str,
) -> Result<Option<LastCopy>, GitError> {
    let gates = source.list_checkpoints(execution)?.into_iter();
    let gates = gates.filter_map(|c| Some((gate_number(&c.step)?, c)));
    let Some((_, last)) = gates.max_by_key(|(number, _)| *number) else {
        return Ok(None);
    };
    let mut bases = Vec::new();
    for base in [
        format!("refs/heads/{branch}"),
        "HEAD".to_owned(),
        "refs/remotes/origin/HEAD".to_owned(),
    ] {
        if source.resolve(&base)?.is_some() {
            bases.push(base);
        }
    }
    let copy = |files, reason, tree| LastCopy {
        name: last.step.clone(),
        git_ref: last.reference.clone(),
        tree,
        files,
        reason,
    };
    let tree = source.tree_of(&last.commit)?;
    let parent = source.resolve(&format!("{}^", last.commit))?;
    if let Some(parent) = &parent {
        let changed = |from: &str| -> Result<BTreeSet<String>, GitError> {
            let files = source.changes_between(from, &last.commit)?.into_iter();
            Ok(files
                .flat_map(|f| [Some(f.path), f.from])
                .flatten()
                .collect())
        };
        let mut left = changed(parent)?;
        for base in &bases {
            if left.is_empty() {
                break;
            }
            // Committed since, as they were.
            let missing = changed(base)?;
            if left.is_disjoint(&missing) {
                left.clear();
            }
        }
        if !left.is_empty() {
            return Ok(Some(copy(left.len(), KeepReason::UncommittedChanges, tree)));
        }
        for base in &bases {
            if source.is_ancestor(parent, base)? {
                return Ok(None);
            }
        }
    }
    Ok(Some(copy(0, KeepReason::Unmerged, tree)))
}
