//! The code of a run around a `human_gate` (spec §8 "Reviewing the result"): snapshots of its
//! repositories, what changed by hand since one, and the changes since the last review.
//!
//! Everything here reads the working trees (or the history of one that is gone, see
//! [`crate::lost`]) and writes hidden refs only: the files, the index
//! and the branches are left as they are.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use honeypot_core::{EditedFile, FileChange, HandCommit, RepoEdits, RepoMark};
use honeypot_git::{Change, PathChange, Repo};
use serde::Serialize;

use crate::error::WorkspaceError;
use crate::lost::{Code, Lost, Traces};
use crate::workspace::{Workspace, WorkspaceMode};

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

/// The number [`gate_checkpoint`] wrote in `name`.
pub(crate) fn gate_number(name: &str) -> Option<u64> {
    let number = name.strip_prefix(OWN_PREFIX)?.strip_prefix("gate-")?;
    number.parse().ok()
}

/// A repository of a run, by name, and where its code is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub repo: String,
    /// The folder where its agents work; the repository itself when that folder is gone. Any
    /// snapshot can be read from it, but only [`Place::code`] says what the code is now.
    pub workdir: PathBuf,
    pub(crate) lost: Option<Lost>,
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
    /// The repositories of the run and where its code is.
    pub fn places(&self, traces: Traces<'_>) -> Vec<Place> {
        let place = |repo: &crate::workspace::RepoWorkspace| match self.mode() {
            WorkspaceMode::CurrentBranch => Place::here(&repo.name, &repo.workdir),
            WorkspaceMode::Worktree => Place::of_worktree(
                &repo.name,
                &repo.source,
                &repo.workdir,
                repo.branch.as_deref(),
                traces,
            ),
        };
        self.repos().iter().map(place).collect()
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
        marks.push(if place.is_lost() {
            let code = place.code_with(&git)?;
            let rev = code.rev.as_deref().unwrap_or(&code.tree);
            RepoMark {
                repo: place.repo.clone(),
                git_ref: git.keep_revision(execution, rev, name)?,
                head: code.head,
                branch: code.branch,
            }
        } else {
            RepoMark {
                repo: place.repo.clone(),
                git_ref: git.create_checkpoint(execution, name)?.reference,
                head: git.head()?,
                branch: git.current_branch()?,
            }
        });
    }
    Ok(marks)
}

/// What changed in the repositories since `marks`.
pub fn edits_since(places: &[Place], marks: &[RepoMark]) -> Result<Edits, WorkspaceError> {
    let mut out = Edits::default();
    for place in places {
        let git = Repo::open(&place.workdir)?;
        let code = place.code_with(&git)?;
        if !out.revision.is_empty() {
            out.revision.push('+');
        }
        out.revision.push_str(&code.revision());
        let Some(mark) = marks.iter().find(|m| m.repo == place.repo) else {
            continue;
        };
        let edits = repo_edits(&git, mark, code)?;
        if !edits.is_empty() {
            out.repos.push(edits);
        }
    }
    Ok(out)
}

fn repo_edits(git: &Repo, mark: &RepoMark, code: Code) -> Result<RepoEdits, WorkspaceError> {
    let mut out = RepoEdits {
        repo: mark.repo.clone(),
        ..RepoEdits::default()
    };
    if git.resolve(&mark.git_ref)?.is_none() {
        out.unknown = true;
        return Ok(out);
    }
    let files = git.changes_between(&mark.git_ref, &code.tree)?;
    out.more_files = left(files.len(), MAX_FILES);
    out.files = files.into_iter().take(MAX_FILES).map(edited).collect();
    let since = git.commits_up_to(code.head, mark.head.as_deref(), MAX_COMMITS)?;
    // Another branch at the same commit: the commits to come go elsewhere.
    out.rewritten = since.rewritten || code.branch != mark.branch;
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

/// Diff of the code of every repository against its base (`bases[repo]`, else its last commit).
pub fn diff(places: &[Place], bases: &BTreeMap<String, String>) -> Result<String, WorkspaceError> {
    let mut out = String::new();
    for place in places {
        let base = bases.get(&place.repo).map(String::as_str);
        let git = Repo::open(&place.workdir)?;
        if base.is_none() && git.head()?.is_none() {
            continue;
        }
        let diff = place.diff(&git, base)?;
        if places.len() > 1 {
            out.push_str(&format!("# repository: {}\n", place.repo));
        }
        out.push_str(&diff);
    }
    Ok(out)
}

/// What to compare a repository with to show the changes since the last review, whose mark is
/// `mark`: the ref of the mark while it is good.
pub fn review_base(
    place: &Place,
    mark: Option<&RepoMark>,
) -> Result<(Base, Option<String>), WorkspaceError> {
    let Some(mark) = mark else {
        return Ok((Base::Gone, None));
    };
    let git = Repo::open(&place.workdir)?;
    if git.resolve(&mark.git_ref)?.is_none() {
        return Ok((Base::Gone, None));
    }
    let head = match place.is_lost() {
        true => place.code_with(&git)?.head,
        false => git.head()?,
    };
    if git.commits_up_to(head, mark.head.as_deref(), 0)?.rewritten {
        return Ok((Base::Rewritten, None));
    }
    Ok((Base::LastReview, Some(mark.git_ref.clone())))
}
