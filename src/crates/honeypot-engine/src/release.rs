//! Frees what a finished execution leaves behind when its task is closed (spec §8,
//! "Fermer une tâche"): worktrees, hidden checkpoint refs, the `hp/<task>/<run>` branch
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
use honeypot_store::TaskLayout;
use serde::{Deserialize, Serialize};

use crate::workspace::remove_empty_worktree_dirs;

/// What [`release_execution`] looks at for one execution.
#[derive(Debug, Clone)]
pub struct ReleaseTarget {
    pub execution: ExecutionId,
    /// The folder of the execution's task: the run's worktrees, their branch and its
    /// agents' session directories are derived from it.
    pub folder: TaskLayout,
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
    let Names { worktrees, branch } = Names::of(target);
    for repo in &target.repos {
        let worktree = worktrees.join(&repo.name);
        release_repo(target, repo, &worktree, &branch, &mut report);
    }
    // Only removed when empty: a kept worktree stays where it is.
    remove_empty_worktree_dirs(&worktrees);
    let session_dir = target.folder.run_sessions(&target.execution);
    if session_dir.exists() {
        let line = ReleasedResource::new(
            target,
            None,
            ResourceKind::SessionDir,
            session_dir.display().to_string(),
        );
        report.push(match std::fs::remove_dir_all(&session_dir) {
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
    branch: &str,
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

    // 3. The `hp/<task>/<run>` branch, only when its work is merged.
    if !matches!(source.resolve(&format!("refs/heads/{branch}")), Ok(Some(_))) {
        return;
    }
    let line = ReleasedResource::new(target, name, ResourceKind::Branch, branch.to_owned());
    if worktree_kept {
        report.push(line.kept(KeepReason::WorktreeKept));
        return;
    }
    if source.current_branch().ok().flatten().as_deref() == Some(branch) {
        report.push(line.kept(KeepReason::CheckedOut));
        return;
    }
    let merged = match is_merged(&source, branch) {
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
    report.push(match source.delete_branch(branch) {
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

/// Why work would be lost with a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskKind {
    /// Files of a worktree that are not committed.
    UncommittedFiles,
    /// Commits held by the task's branch alone.
    UnmergedCommits,
    /// Git cannot read the worktree or the repository: what it holds is unknown.
    Unreadable,
}

/// Work that exists nowhere else, and that [`purge_execution`] destroys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkAtRisk {
    pub execution: ExecutionId,
    pub repo: String,
    pub kind: RiskKind,
    /// The path of the worktree, or the name of the branch.
    pub target: String,
    /// Files or commits; `None` when unreadable.
    pub count: Option<usize>,
    /// Identifies the content: it changes when the work changes.
    pub state: String,
}

/// The names shared by [`release_execution`], [`work_at_risk`] and [`purge_execution`].
struct Names {
    worktrees: PathBuf,
    branch: String,
}

impl Names {
    fn of(target: &ReleaseTarget) -> Self {
        let name = TaskLayout::run_worktree_name(&target.execution);
        Self {
            worktrees: target.folder.worktree(&name),
            branch: Repo::task_branch(target.folder.name(), &name),
        }
    }
}

/// What would be lost with an execution. Read-only.
pub fn work_at_risk(target: &ReleaseTarget) -> Vec<WorkAtRisk> {
    let names = Names::of(target);
    let siblings = Repo::task_branch(target.folder.name(), "x");
    let siblings = format!("{}*", siblings.trim_end_matches('x'));
    let mut found = Vec::new();
    for repo in &target.repos {
        let line = |kind, what: String, count, state| WorkAtRisk {
            execution: target.execution.clone(),
            repo: repo.name.clone(),
            kind,
            target: what,
            count,
            state,
        };
        let worktree = names.worktrees.join(&repo.name);
        if worktree.exists() {
            let path = worktree.display().to_string();
            let read = Repo::open(&worktree).and_then(|wt| {
                let files = wt.status_summary()?.dirty;
                let state = if files > 0 {
                    wt.working_tree_id()?
                } else {
                    String::new()
                };
                Ok((files, state))
            });
            match read {
                Ok((0, _)) => {}
                Ok((files, state)) => {
                    found.push(line(RiskKind::UncommittedFiles, path, Some(files), state));
                }
                Err(e) => found.push(line(RiskKind::Unreadable, path, None, e.to_string())),
            }
        }
        let read = Repo::open(&repo.source).and_then(|source| {
            let tip = source.resolve(&format!("refs/heads/{}", names.branch))?;
            // The branch checked out in the repository itself is kept.
            let kept = source.current_branch()?.as_deref() == Some(names.branch.as_str());
            match tip {
                Some(tip) if !kept => Ok((source.unmerged_commits(&names.branch, &siblings)?, tip)),
                _ => Ok((0, String::new())),
            }
        });
        match read {
            Ok((0, _)) => {}
            Ok((commits, tip)) => found.push(line(
                RiskKind::UnmergedCommits,
                names.branch.clone(),
                Some(commits),
                tip,
            )),
            Err(e) => found.push(line(
                RiskKind::Unreadable,
                repo.source.display().to_string(),
                None,
                e.to_string(),
            )),
        }
    }
    found
}

/// Destroys what an execution left in the repositories, unmerged work included: the task
/// is deleted and the human confirmed. Best effort, like [`release_execution`]. The
/// repositories themselves, their remotes and the branch they have checked out stay.
pub fn purge_execution(target: &ReleaseTarget) -> Vec<ReleasedResource> {
    let names = Names::of(target);
    let mut report = Vec::new();
    for repo in &target.repos {
        purge_repo(target, repo, &names, &mut report);
    }
    remove_empty_worktree_dirs(&names.worktrees);
    report
}

/// On Windows a file stays locked for a moment after the program that used it stopped.
pub fn retry_locked(mut action: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    for attempt in 1..=6u64 {
        if action().is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(100 * attempt));
    }
    action()
}

fn purge_repo(
    target: &ReleaseTarget,
    repo: &ReleaseRepo,
    names: &Names,
    report: &mut Vec<ReleasedResource>,
) {
    let line = |kind, what| ReleasedResource::new(target, Some(&repo.name), kind, what);
    let worktree = names.worktrees.join(&repo.name);
    if worktree.exists() {
        // Not `git worktree remove`: the standard library removes a junction itself, never
        // the files behind it (a `node_modules` shared with the repository, for example).
        let removed = retry_locked(|| std::fs::remove_dir_all(&worktree));
        let line = line(ResourceKind::Worktree, worktree.display().to_string());
        report.push(match removed {
            Ok(()) => line,
            Err(e) => line.failed(e),
        });
    }
    let source = match Repo::open(&repo.source) {
        Ok(source) => source,
        Err(e) => {
            report.push(line(ResourceKind::Branch, names.branch.clone()).failed(e));
            return;
        }
    };
    if let Err(e) = source.prune_worktrees() {
        tracing::debug!(error = %e, "git worktree prune");
    }
    let prefix = format!("{CHECKPOINT_NAMESPACE}/{}/", target.execution);
    match source.delete_checkpoints(target.execution.as_str()) {
        Ok(0) => {}
        Ok(_) => report.push(line(ResourceKind::CheckpointRefs, prefix)),
        Err(e) => report.push(line(ResourceKind::CheckpointRefs, prefix).failed(e)),
    }
    let branch = &names.branch;
    if !matches!(source.resolve(&format!("refs/heads/{branch}")), Ok(Some(_))) {
        return;
    }
    let line = line(ResourceKind::Branch, branch.clone());
    if source.current_branch().ok().flatten().as_deref() == Some(branch.as_str()) {
        report.push(line.kept(KeepReason::CheckedOut));
        return;
    }
    report.push(match source.delete_branch(branch) {
        Ok(()) => line,
        Err(e) => line.failed(e),
    });
}
