//! The code of a run around a `human_gate` (spec §8 "Reviewing the result"): snapshots of its
//! repositories, what changed by hand since one, and the changes since the last review.
//!
//! Everything here reads the working trees and writes hidden refs only: the files, the index
//! and the branches are left as they are.

use std::path::{Path, PathBuf};

use honeypot_core::{EditedFile, FileChange, HandCommit, RepoEdits, RepoMark};
use honeypot_git::{Change, PathChange, Repo};
use serde::Serialize;

use crate::error::WorkspaceError;
use crate::workspace::Workspace;

/// Files and commits described for one repository; the others are counted.
pub(crate) const MAX_FILES: usize = 200;
const MAX_COMMITS: usize = 20;

/// Checkpoint names HoneyPot takes for itself start with this: no step is called so.
pub(crate) const OWN_PREFIX: &str = "__hp-";

/// Name of the checkpoint a run is compared with: the code before its first step, which going
/// back to that step does not replace.
pub fn start_checkpoint() -> String {
    format!("{OWN_PREFIX}start")
}

/// Name of the snapshot taken at the journal sequence number `seq`.
pub fn gate_checkpoint(seq: u64) -> String {
    format!("{OWN_PREFIX}gate-{seq}")
}

/// A repository of a run, by name, and the folder where its agents work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub repo: String,
    pub workdir: PathBuf,
}

/// What changed in the repositories since their marks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edits {
    /// Names the content of all the repositories: another one means that something changed.
    pub revision: String,
    /// Only those where something changed.
    pub repos: Vec<RepoEdits>,
}

/// What the changes of a repository are compared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Base {
    /// The code at the last review.
    LastReview,
    /// The snapshot of the last review is gone: all the changes.
    Gone,
    /// The branch was rebased, reset or switched since: all the changes, or those of others
    /// would show as new.
    Rewritten,
}

/// The changes of one repository since the last review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoSince {
    pub repo: String,
    pub base: Base,
}

impl Workspace {
    /// The repositories of the run and where its agents work.
    pub fn places(&self) -> Vec<Place> {
        self.repos()
            .iter()
            .map(|repo| Place {
                repo: repo.name.clone(),
                workdir: repo.workdir.clone(),
            })
            .collect()
    }

    /// Gives the first checkpoint of each repository a name of its own ([`start_checkpoint`]).
    pub fn keep_start(
        &self,
        execution: &str,
        step: &str,
        repos: &[String],
    ) -> Result<(), WorkspaceError> {
        for repo in self.repos().iter().filter(|r| repos.contains(&r.name)) {
            Repo::open(&repo.workdir)?.keep_checkpoint(execution, step, &start_checkpoint())?;
        }
        Ok(())
    }
}

/// Snapshots every repository under the checkpoint `name`.
pub fn mark(
    places: &[Place],
    execution: &str,
    name: &str,
) -> Result<Vec<RepoMark>, WorkspaceError> {
    let mut marks = Vec::new();
    for place in places {
        let git = Repo::open(&place.workdir)?;
        marks.push(RepoMark {
            repo: place.repo.clone(),
            git_ref: git.create_checkpoint(execution, name)?.reference,
            head: git.head()?,
            branch: git.current_branch()?,
        });
    }
    Ok(marks)
}

/// What changed in the repositories since `marks`.
pub fn edits_since(places: &[Place], marks: &[RepoMark]) -> Result<Edits, WorkspaceError> {
    let mut out = Edits::default();
    for place in places {
        let git = Repo::open(&place.workdir)?;
        let tree = git.working_tree_id()?;
        let head = git.head()?;
        if !out.revision.is_empty() {
            out.revision.push('+');
        }
        out.revision.push_str(&tree);
        out.revision.push('.');
        out.revision.push_str(head.as_deref().unwrap_or("none"));
        let Some(mark) = marks.iter().find(|m| m.repo == place.repo) else {
            continue;
        };
        let edits = repo_edits(&git, mark, &tree)?;
        if !edits.is_empty() {
            out.repos.push(edits);
        }
    }
    Ok(out)
}

fn repo_edits(git: &Repo, mark: &RepoMark, tree: &str) -> Result<RepoEdits, WorkspaceError> {
    let mut out = RepoEdits {
        repo: mark.repo.clone(),
        ..RepoEdits::default()
    };
    if git.resolve(&mark.git_ref)?.is_none() {
        out.unknown = true;
        return Ok(out);
    }
    let files = git.changes_between(&mark.git_ref, tree)?;
    out.more_files = left(files.len(), MAX_FILES);
    out.files = files.into_iter().take(MAX_FILES).map(edited).collect();
    let since = git.commits_since(mark.head.as_deref(), MAX_COMMITS)?;
    // Another branch at the same commit: the commits to come go elsewhere.
    out.rewritten = since.rewritten || git.current_branch()? != mark.branch;
    out.more_commits = since
        .total
        .saturating_sub(u32::try_from(since.commits.len()).unwrap_or(u32::MAX));
    out.commits = since
        .commits
        .into_iter()
        .map(|commit| HandCommit {
            id: commit.short,
            title: commit.title,
            author: commit.author,
        })
        .collect();
    Ok(out)
}

pub(crate) fn left(count: usize, most: usize) -> u32 {
    u32::try_from(count.saturating_sub(most)).unwrap_or(u32::MAX)
}

pub(crate) fn edited(file: PathChange) -> EditedFile {
    EditedFile {
        change: match file.change {
            Change::Added => FileChange::Added,
            Change::Deleted => FileChange::Deleted,
            Change::Renamed => FileChange::Renamed,
            Change::Modified | Change::Conflicted => FileChange::Modified,
        },
        path: file.path,
        from: file.from,
        added: file.added,
        removed: file.removed,
    }
}

/// The ref a run of `execution` is compared with in this repository: the code before its first
/// step. `first` is its first checkpoint, for a run older than [`start_checkpoint`].
pub fn start_ref(
    workdir: &Path,
    execution: &str,
    first: Option<&str>,
) -> Result<Option<String>, WorkspaceError> {
    let git = Repo::open(workdir)?;
    let start = Repo::checkpoint_ref(execution, &start_checkpoint())?;
    Ok(if git.resolve(&start)?.is_some() {
        Some(start)
    } else {
        first.map(str::to_owned)
    })
}

/// What to compare a repository with to show the changes since the last review, whose mark is
/// `mark`: the ref of the mark while it is good.
pub fn review_base(
    workdir: &Path,
    mark: Option<&RepoMark>,
) -> Result<(Base, Option<String>), WorkspaceError> {
    let Some(mark) = mark else {
        return Ok((Base::Gone, None));
    };
    let git = Repo::open(workdir)?;
    if git.resolve(&mark.git_ref)?.is_none() {
        return Ok((Base::Gone, None));
    }
    if git.commits_since(mark.head.as_deref(), 0)?.rewritten {
        return Ok((Base::Rewritten, None));
    }
    Ok((Base::LastReview, Some(mark.git_ref.clone())))
}
