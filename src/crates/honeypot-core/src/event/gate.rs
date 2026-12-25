//! What happens to the code while a run waits at a `human_gate` (spec §8 "Reviewing the
//! result"): the snapshots taken when it opens and when it is answered, the files somebody
//! changed by hand in between, and the comments written on the lines.

use serde::{Deserialize, Serialize};

use super::ReviewSeen;
use crate::{RequestId, StepId};

/// One repository at a moment: a snapshot of its files, and where its branch was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoMark {
    pub repo: String,
    /// Hidden ref of the snapshot.
    pub git_ref: String,
    /// Last commit of the branch; `None` without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// `None` when HEAD is detached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

/// A gate waits for the human. A gate asked again after a restart keeps its first snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateOpened {
    pub step: StepId,
    pub repos: Vec<RepoMark>,
}

/// How a file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChange {
    Added,
    Modified,
    Deleted,
    Renamed,
}

/// A file that is not as it was when the gate opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditedFile {
    pub path: String,
    /// Its former path, for a rename.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub change: FileChange,
    /// Lines; 0 for a binary file.
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
}

/// A commit made while the gate waited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandCommit {
    /// Short id.
    pub id: String,
    pub title: String,
    pub author: String,
}

/// What changed in one repository while a gate waited.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoEdits {
    pub repo: String,
    pub files: Vec<EditedFile>,
    /// Files that are not in `files`, which has a limit.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_files: u32,
    /// Newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commits: Vec<HandCommit>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_commits: u32,
    /// The branch no longer holds the commit it was on: rebased, reset or switched.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rewritten: bool,
    /// The snapshot is gone: nothing can be compared.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unknown: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // The signature serde asks for.
fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl RepoEdits {
    /// Adds what changed after these edits, in the same repository.
    pub fn add(&mut self, later: &Self) {
        for file in &later.files {
            match self.files.iter_mut().find(|known| known.path == file.path) {
                Some(known) => {
                    // A new file that is edited again is still a new one.
                    if !(known.change == FileChange::Added && file.change == FileChange::Modified) {
                        known.change = file.change;
                    }
                    known.from = known.from.take().or_else(|| file.from.clone());
                    known.added = known.added.saturating_add(file.added);
                    known.removed = known.removed.saturating_add(file.removed);
                }
                None => self.files.push(file.clone()),
            }
        }
        self.more_files = self.more_files.saturating_add(later.more_files);
        self.commits.splice(0..0, later.commits.iter().cloned());
        self.more_commits = self.more_commits.saturating_add(later.more_commits);
        self.rewritten |= later.rewritten;
        self.unknown |= later.unknown;
    }

    /// Nothing happened there.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.commits.is_empty() && !self.rewritten && !self.unknown
    }

    pub fn file_count(&self) -> u32 {
        u32::try_from(self.files.len())
            .unwrap_or(u32::MAX)
            .saturating_add(self.more_files)
    }

    pub fn commit_count(&self) -> u32 {
        u32::try_from(self.commits.len())
            .unwrap_or(u32::MAX)
            .saturating_add(self.more_commits)
    }
}

/// The files changed by hand while the gate waited. No agent of the run was at work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandEdits {
    pub step: StepId,
    /// The run works directly on the branch of the repository: something else than the human
    /// may have changed it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// Only the repositories where something changed; none is possible.
    pub repos: Vec<RepoEdits>,
}

/// Which text of the file a comment is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteSide {
    /// Before the run.
    Old,
    /// As it was when the comment was written.
    New,
    /// As it was at the review before that one.
    Reviewed,
}

/// The lines a comment is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteLines {
    pub side: NoteSide,
    pub start: u32,
    /// Included.
    pub end: u32,
}

/// A comment of the human on the changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewNote {
    pub path: String,
    /// `None` for a comment on the whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<NoteLines>,
    /// The code of these lines when the comment was written.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub code: String,
    pub text: String,
}

/// The human answered a gate. The snapshot is what they had before them: the next review
/// compares with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateAnswered {
    pub request: RequestId,
    pub step: StepId,
    /// A review, not a question.
    #[serde(default)]
    pub review: bool,
    pub repos: Vec<RepoMark>,
    /// What they wrote beside the comments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<ReviewNote>,
    /// What they had before them, and what they decided for the open points.
    #[serde(default, skip_serializing_if = "ReviewSeen::is_empty")]
    pub saw: ReviewSeen,
}
