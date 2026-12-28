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

use crate::last_copy::{LastCopy, last_copy};
use crate::lost::is_worktree;
use crate::workspace::{WorkspaceMode, remove_empty_worktree_dirs};

/// What [`release_execution`] looks at for one execution.
#[derive(Debug, Clone)]
pub struct ReleaseTarget {
    pub execution: ExecutionId,
    /// The folder of the execution's task: the run's worktrees, their branch and its
    /// agents' session directories are derived from it.
    pub folder: TaskLayout,
    /// Where the run itself worked.
    pub mode: WorkspaceMode,
    /// The named worktrees its agents asked for.
    pub worktrees: Vec<String>,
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
    /// another online branch.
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
    let sets = Names::all(target);
    for repo in &target.repos {
        release_repo(target, repo, &sets, &mut report);
    }
    // Only removed when empty: a kept worktree stays where it is.
    for set in &sets {
        remove_empty_worktree_dirs(&set.worktrees);
    }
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
    sets: &[Names],
    report: &mut Vec<ReleasedResource>,
) {
    let line = |kind, what| ReleasedResource::new(target, Some(&repo.name), kind, what);
    let source = match Repo::open(&repo.source) {
        Ok(source) => source,
        Err(e) => {
            for set in sets {
                let worktree = set.worktrees.join(&repo.name);
                if worktree.exists() {
                    let line = line(ResourceKind::Worktree, worktree.display().to_string());
                    report.push(line.failed(&e));
                }
            }
            return;
        }
    };

    // Asked before its folder goes: it is gone already when something else removed it.
    let last = last_copy_of(target, repo, sets, &source);

    // 1. The worktrees, unless they hold uncommitted work.
    let mut kept = Vec::new();
    for set in sets {
        let worktree = set.worktrees.join(&repo.name);
        if worktree.exists() {
            let line = line(ResourceKind::Worktree, worktree.display().to_string());
            let line = release_worktree(&source, &worktree, line);
            if line.outcome != ReleaseOutcome::Freed {
                kept.push(&set.branch);
            }
            report.push(line);
        }
    }
    if let Err(e) = source.prune_worktrees() {
        tracing::debug!(error = %e, "git worktree prune");
    }

    // 2. The hidden checkpoint refs (shared by the repository and its worktrees).
    let prefix = format!("{CHECKPOINT_NAMESPACE}/{}/", target.execution);
    let refs = line(ResourceKind::CheckpointRefs, prefix);
    let execution = target.execution.as_str();
    match last {
        Ok(None) => match source.delete_checkpoints(execution) {
            Ok(0) => {}
            Ok(_) => report.push(refs),
            Err(e) => report.push(refs.failed(e)),
        },
        Ok(Some(last)) => {
            if let Err(e) = source.forget_checkpoints(execution, |name| name != last.name) {
                report.push(refs.failed(e));
            }
            let kept = line(ResourceKind::CheckpointRefs, last.git_ref);
            report.push(kept.kept(last.reason));
        }
        // Not known to be safe: nothing goes.
        Err(e) => report.push(refs.failed(e)),
    }

    // 3. The `hp/<task>/<worktree>` branches, only when their work is merged. The branch of
    // the run comes last: work merged into it is safe as long as it is there.
    let run = sets.first().map(|set| &set.branch);
    for set in sets.iter().skip(1).chain(sets.first()) {
        let branch = &set.branch;
        if !matches!(source.resolve(&format!("refs/heads/{branch}")), Ok(Some(_))) {
            continue;
        }
        let line = line(ResourceKind::Branch, branch.clone());
        let into = run.filter(|run| *run != branch);
        report.push(release_branch(
            &source,
            branch,
            into,
            kept.contains(&branch),
            line,
        ));
    }
}

/// The snapshot that alone holds the work of the run, when its worktree is gone.
fn last_copy_of(
    target: &ReleaseTarget,
    repo: &ReleaseRepo,
    sets: &[Names],
    source: &Repo,
) -> Result<Option<LastCopy>, honeypot_git::GitError> {
    match sets.first() {
        Some(run)
            if target.mode == WorkspaceMode::Worktree
                && !is_worktree(&run.worktrees.join(&repo.name)) =>
        {
            last_copy(source, target.execution.as_str(), &run.branch)
        }
        _ => Ok(None),
    }
}

fn release_worktree(source: &Repo, worktree: &Path, line: ReleasedResource) -> ReleasedResource {
    let dirty = Repo::open(worktree)
        .ok()
        // A worktree git cannot read any more holds nothing git could keep.
        .is_some_and(|wt| wt.has_uncommitted_changes().unwrap_or(true));
    if dirty {
        return line.kept(KeepReason::UncommittedChanges);
    }
    if let Err(e) = source.remove_worktree(worktree, true) {
        tracing::debug!(dir = %worktree.display(), error = %e, "git worktree remove");
    }
    if !worktree.exists() {
        return line;
    }
    match std::fs::remove_dir_all(worktree) {
        Ok(()) => line,
        Err(e) => line.failed(e),
    }
}

fn release_branch(
    source: &Repo,
    branch: &str,
    into: Option<&String>,
    worktree_kept: bool,
    line: ReleasedResource,
) -> ReleasedResource {
    if worktree_kept {
        return line.kept(KeepReason::WorktreeKept);
    }
    if source.current_branch().ok().flatten().as_deref() == Some(branch) {
        return line.kept(KeepReason::CheckedOut);
    }
    match is_merged(source, branch, into) {
        Ok(true) => {}
        Ok(false) => return line.kept(KeepReason::Unmerged),
        Err(e) => return line.failed(e),
    }
    match source.delete_branch(branch) {
        Ok(()) => line,
        Err(e) => line.failed(e),
    }
}

/// Is every commit of `branch` already in the repository's base branch: the branch
/// checked out in the repository (`HEAD`), or the remote default branch
/// (`origin/HEAD`, a pull request merged upstream), or another online branch? The local branch
/// `into` counts too.
fn is_merged(
    source: &Repo,
    branch: &str,
    into: Option<&String>,
) -> Result<bool, honeypot_git::GitError> {
    let tip = format!("refs/heads/{branch}");
    let mut bases = Vec::new();
    if source.head()?.is_some() {
        bases.push("HEAD".to_owned());
    }
    let others = into.map(|into| format!("refs/heads/{into}"));
    for name in others
        .into_iter()
        .chain(["refs/remotes/origin/HEAD".to_owned()])
    {
        if source.resolve(&name)?.is_some() {
            bases.push(name);
        }
    }
    for base in bases {
        if source.is_ancestor(&tip, &base)? {
            return Ok(true);
        }
    }
    // A run may start from another online branch than the main one, and end there.
    source.is_held_online(branch)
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

/// A worktree set: the names shared by [`release_execution`], [`work_at_risk`] and
/// [`purge_execution`].
pub(crate) struct Names {
    pub name: String,
    pub worktrees: PathBuf,
    branch: String,
}

impl Names {
    /// The set of the run itself, then those its agents asked for.
    pub fn all(target: &ReleaseTarget) -> Vec<Self> {
        std::iter::once(TaskLayout::run_worktree_name(&target.execution))
            .chain(target.worktrees.iter().cloned())
            .map(|name| Self {
                worktrees: target.folder.worktree(&name),
                branch: Repo::task_branch(target.folder.name(), &name),
                name,
            })
            .collect()
    }
}

/// What would be lost with an execution. Read-only.
pub fn work_at_risk(target: &ReleaseTarget) -> Vec<WorkAtRisk> {
    let sets = Names::all(target);
    let siblings = Repo::task_branch(target.folder.name(), "x");
    let siblings = format!("{}*", siblings.trim_end_matches('x'));
    let mut found = Vec::new();
    let pairs = target
        .repos
        .iter()
        .flat_map(|repo| sets.iter().map(move |names| (repo, names)));
    for (repo, names) in pairs {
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
    for repo in &target.repos {
        let Ok(source) = Repo::open(&repo.source) else {
            continue; // Said above.
        };
        // The folder is gone: a snapshot is all that is left of its files.
        if let Ok(Some(last)) = last_copy_of(target, repo, &sets, &source) {
            found.push(WorkAtRisk {
                execution: target.execution.clone(),
                repo: repo.name.clone(),
                kind: match last.reason {
                    KeepReason::UncommittedChanges => RiskKind::UncommittedFiles,
                    _ => RiskKind::UnmergedCommits,
                },
                target: last.git_ref,
                count: (last.files > 0).then_some(last.files),
                state: last.tree,
            });
        }
    }
    found
}

/// Destroys what an execution left in the repositories, unmerged work included: the task
/// is deleted and the human confirmed. Best effort, like [`release_execution`]. The
/// repositories themselves, their remotes and the branch they have checked out stay.
pub fn purge_execution(target: &ReleaseTarget) -> Vec<ReleasedResource> {
    let sets = Names::all(target);
    let mut report = Vec::new();
    for names in &sets {
        for repo in &target.repos {
            purge_repo(target, repo, names, &mut report);
        }
        remove_empty_worktree_dirs(&names.worktrees);
    }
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
