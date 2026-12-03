//! Frees what a finished execution leaves behind when its task is closed (spec §8,
//! "Fermer une tâche"): worktrees, hidden checkpoint refs, the `hp/<execution>` branch
//! when it holds no unmerged work, and the agents' session directories.
//!
//! Everything is best effort: each resource is reported as freed, kept (with the
//! reason) or failed (with the error), and one failure never stops the others.
//! Work that is not merged anywhere is **never** deleted: a dirty worktree and an
//! unmerged branch are kept.
//!
//! Git calls are short and synchronous (the `git` CLI): call from a blocking context.

use std::path::{Path, PathBuf};

use honeypot_core::ExecutionId;
use honeypot_git::{CHECKPOINT_NAMESPACE, Repo};
use serde::{Deserialize, Serialize};

/// What [`release_execution`] looks at for one execution.
#[derive(Debug, Clone)]
pub struct ReleaseTarget {
    pub execution: ExecutionId,
    /// The execution's data folder (`…/executions/<id>`); worktrees live in
    /// `worktrees/<repo>` under it.
    pub exec_dir: PathBuf,
    /// The agents' session directories of the execution (`<data>/sessions/<id>`).
    pub session_dir: PathBuf,
    /// The repositories the execution may have touched.
    pub repos: Vec<ReleaseRepo>,
}

/// A repository declared in `project.yaml`.
#[derive(Debug, Clone)]
pub struct ReleaseRepo {
    pub name: String,
    /// The repository itself (never removed).
    pub source: PathBuf,
}

/// Kind of resource handled when a task is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Worktree,
    CheckpointRefs,
    Branch,
    SessionDir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseOutcome {
    Freed,
    Kept,
    Failed,
}

/// Why a resource was kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepReason {
    /// The branch has commits that are in neither the repository's current branch nor
    /// its `origin/HEAD`.
    Unmerged,
    /// The worktree has modified or untracked files.
    UncommittedChanges,
    /// The branch is still checked out by a worktree that was kept.
    WorktreeKept,
    /// The branch is the one checked out in the repository.
    CheckedOut,
}

/// One line of the close report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleasedResource {
    pub execution: ExecutionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    pub kind: ResourceKind,
    /// A path, a branch name or a ref prefix.
    pub target: String,
    pub outcome: ReleaseOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<KeepReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ReleasedResource {
    fn new(target: &ReleaseTarget, repo: Option<&str>, kind: ResourceKind, what: String) -> Self {
        Self {
            execution: target.execution.clone(),
            repo: repo.map(str::to_owned),
            kind,
            target: what,
            outcome: ReleaseOutcome::Freed,
            reason: None,
            error: None,
        }
    }

    fn kept(mut self, reason: KeepReason) -> Self {
        self.outcome = ReleaseOutcome::Kept;
        self.reason = Some(reason);
        self
    }

    fn failed(mut self, error: impl ToString) -> Self {
        self.outcome = ReleaseOutcome::Failed;
        self.error = Some(error.to_string());
        self
    }
}

/// Frees the resources of one finished execution. Never fails: problems are lines of
/// the report. Resources already gone are not reported.
pub fn release_execution(target: &ReleaseTarget) -> Vec<ReleasedResource> {
    let mut report = Vec::new();
    let worktrees = target.exec_dir.join("worktrees");
    for repo in &target.repos {
        release_repo(target, repo, &worktrees.join(&repo.name), &mut report);
    }
    // Only removed when empty: a kept worktree stays where it is.
    if worktrees.is_dir() {
        let _ = std::fs::remove_dir(&worktrees);
    }
    if target.session_dir.exists() {
        let line = ReleasedResource::new(
            target,
            None,
            ResourceKind::SessionDir,
            target.session_dir.display().to_string(),
        );
        report.push(match std::fs::remove_dir_all(&target.session_dir) {
            Ok(()) => line,
            Err(e) => line.failed(e),
        });
    }
    report
}

fn release_repo(
    target: &ReleaseTarget,
    repo: &ReleaseRepo,
    worktree: &Path,
    report: &mut Vec<ReleasedResource>,
) {
    let name = Some(repo.name.as_str());
    let source = match Repo::open(&repo.source) {
        Ok(source) => source,
        Err(e) => {
            if worktree.exists() {
                let line = ReleasedResource::new(
                    target,
                    name,
                    ResourceKind::Worktree,
                    worktree.display().to_string(),
                );
                report.push(line.failed(e));
            }
            return;
        }
    };

    // 1. The worktree, unless it holds uncommitted work.
    let mut worktree_kept = false;
    if worktree.exists() {
        let line = ReleasedResource::new(
            target,
            name,
            ResourceKind::Worktree,
            worktree.display().to_string(),
        );
        let dirty = Repo::open(worktree)
            .ok()
            // A worktree git cannot read any more holds nothing git could keep.
            .is_some_and(|wt| wt.has_uncommitted_changes().unwrap_or(true));
        if dirty {
            worktree_kept = true;
            report.push(line.kept(KeepReason::UncommittedChanges));
        } else {
            if let Err(e) = source.remove_worktree(worktree, true) {
                tracing::debug!(dir = %worktree.display(), error = %e, "git worktree remove");
            }
            let removed = if worktree.exists() {
                std::fs::remove_dir_all(worktree)
            } else {
                Ok(())
            };
            report.push(match removed {
                Ok(()) => line,
                Err(e) => {
                    worktree_kept = true;
                    line.failed(e)
                }
            });
        }
    }
    if let Err(e) = source.prune_worktrees() {
        tracing::debug!(error = %e, "git worktree prune");
    }

    // 2. The hidden checkpoint refs (shared by the repository and its worktrees).
    let prefix = format!("{CHECKPOINT_NAMESPACE}/{}/", target.execution);
    let line = ReleasedResource::new(target, name, ResourceKind::CheckpointRefs, prefix);
    match source.delete_checkpoints(target.execution.as_str()) {
        Ok(0) => {}
        Ok(_) => report.push(line),
        Err(e) => report.push(line.failed(e)),
    }

    // 3. The `hp/<execution>` branch, only when its work is merged.
    let branch = Repo::worktree_branch(target.execution.as_str());
    if !matches!(source.resolve(&format!("refs/heads/{branch}")), Ok(Some(_))) {
        return;
    }
    let line = ReleasedResource::new(target, name, ResourceKind::Branch, branch.clone());
    if worktree_kept {
        report.push(line.kept(KeepReason::WorktreeKept));
        return;
    }
    if source.current_branch().ok().flatten().as_deref() == Some(branch.as_str()) {
        report.push(line.kept(KeepReason::CheckedOut));
        return;
    }
    let merged = match is_merged(&source, &branch) {
        Ok(merged) => merged,
        Err(e) => {
            report.push(line.failed(e));
            return;
        }
    };
    if !merged {
        report.push(line.kept(KeepReason::Unmerged));
        return;
    }
    report.push(match source.delete_branch(&branch) {
        Ok(()) => line,
        Err(e) => line.failed(e),
    });
}

/// Is every commit of `branch` already in the repository's base branch: the branch
/// checked out in the repository (`HEAD`), or the remote default branch
/// (`origin/HEAD`, a pull request merged upstream)?
fn is_merged(source: &Repo, branch: &str) -> Result<bool, honeypot_git::GitError> {
    let tip = format!("refs/heads/{branch}");
    let mut bases = Vec::new();
    if source.head()?.is_some() {
        bases.push("HEAD");
    }
    if source.resolve("refs/remotes/origin/HEAD")?.is_some() {
        bases.push("refs/remotes/origin/HEAD");
    }
    for base in bases {
        if source.is_ancestor(&tip, base)? {
            return Ok(true);
        }
    }
    Ok(false)
}
