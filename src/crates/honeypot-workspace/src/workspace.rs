//! Where the agents of an execution work (spec §8): one directory per selected
//! repository, either the repository itself ("current branch" mode) or a dedicated
//! git worktree in the task's folder ("worktree" mode). Also the git
//! checkpoints taken before each step that can write.
//!
//! Git calls are short and synchronous (the `git` CLI); they run on the caller's task.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use honeypot_config::model::RepoConfig;
use honeypot_git::Repo;
use serde::{Deserialize, Serialize};

use crate::actions::run_shell_blocking;
use crate::error::WorkspaceError;
use crate::lost::{Traces, is_free};
use crate::marks::Place;

/// Execution mode chosen at launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceMode {
    /// One worktree (and branch `hp/<task>/<run>`) per selected repository.
    Worktree,
    /// Agents work directly on the repository's current branch.
    CurrentBranch,
}

/// One selected repository, as the agents see it.
#[derive(Debug, Clone)]
pub struct RepoWorkspace {
    pub name: String,
    /// The repository declared in `project.yaml`.
    pub source: PathBuf,
    /// Where agents work: `source`, or the worktree.
    pub workdir: PathBuf,
    /// Branch of the worktree (worktree mode).
    pub branch: Option<String>,
    /// Build/test commands for `run_check`.
    pub checks: BTreeMap<String, String>,
}

/// A worktree (and its branch, when this execution created it) made by `prepare`.
struct CreatedWorktree {
    source: PathBuf,
    dir: PathBuf,
    /// `None` when the branch existed before: it is not ours to delete.
    branch: Option<String>,
}

impl CreatedWorktree {
    /// Best effort: removes the worktree directory, prunes git's record of it,
    /// deletes the branch, then removes the worktree folders left empty.
    fn undo(&self) {
        self.remove_dir();
        let Ok(git) = Repo::open(&self.source) else {
            return;
        };
        if let Some(branch) = &self.branch
            && git
                .resolve(&format!("refs/heads/{branch}"))
                .ok()
                .flatten()
                .is_some()
            && let Err(e) = git.delete_branch(branch)
        {
            tracing::warn!(%branch, error = %e, "cannot delete the branch of a failed start");
        }
    }

    /// Best effort: removes the worktree directory and the folders left empty. The branch
    /// stays.
    fn remove_dir(&self) {
        let Ok(git) = Repo::open(&self.source) else {
            return;
        };
        if self.dir.exists() {
            if let Err(e) = git.remove_worktree(&self.dir, true) {
                tracing::debug!(dir = %self.dir.display(), error = %e, "removing a worktree");
            }
            if self.dir.exists()
                && let Err(e) = std::fs::remove_dir_all(&self.dir)
            {
                tracing::warn!(dir = %self.dir.display(), error = %e, "cannot remove a worktree");
            }
        }
        if let Err(e) = git.prune_worktrees() {
            tracing::debug!(error = %e, "pruning worktrees");
        }
        if let Some(set) = self.dir.parent() {
            remove_empty_worktree_dirs(set);
        }
    }
}

/// Removes the folder of a worktree set (`worktrees/<name>`), then `worktrees`, each
/// only when it is empty.
pub fn remove_empty_worktree_dirs(set: &Path) {
    // `remove_dir` refuses a folder that still holds something.
    let _ = std::fs::remove_dir(set);
    if let Some(worktrees) = set.parent() {
        let _ = std::fs::remove_dir(worktrees);
    }
}

/// Runs the `setup` command of a repository in its new worktree.
fn run_setup(repo: &RepoConfig, dir: &Path) -> Result<(), WorkspaceError> {
    let Some(setup) = &repo.setup else {
        return Ok(());
    };
    let out = run_shell_blocking(setup, dir)?;
    if out.success() {
        return Ok(());
    }
    Err(WorkspaceError::Invalid(format!(
        "setup command of repository {:?} failed: {}",
        repo.name,
        out.tail()
    )))
}

fn restore_dir(
    git: &Repo,
    repo: &RepoConfig,
    dir: &Path,
    branch: &str,
    traces: Traces<'_>,
    created: &mut Vec<CreatedWorktree>,
) -> Result<(), WorkspaceError> {
    let place = Place::of_worktree(&repo.name, git.root(), dir, Some(branch), traces);
    let code = match place.code_with(git) {
        Ok(code) => Some(code),
        // Its task was closed: its work went where its branch did.
        Err(WorkspaceError::CodeLost(_)) if !dir.is_dir() => None,
        Err(e) => return Err(e),
    };
    // Git may still know the folder that is gone.
    git.prune_worktrees()?;
    let branch_existed = git.resolve(&format!("refs/heads/{branch}"))?.is_some();
    let attempt = if branch_existed {
        git.add_worktree(dir, branch)
    } else {
        let head = code.as_ref().and_then(|code| code.head.as_deref());
        let base = match head {
            Some(head) => head,
            None => merged_into(git)?,
        };
        git.create_worktree(dir, branch, base)
    };
    created.push(CreatedWorktree {
        source: PathBuf::from(&repo.path),
        dir: dir.to_path_buf(),
        branch: (!branch_existed).then(|| branch.to_owned()),
    });
    attempt?;
    run_setup(repo, dir)?;
    // What was not committed.
    let own = Repo::checkpoint_ref(traces.execution, "x")?;
    let own = own.trim_end_matches('x');
    if let Some(code) = code
        && let Some(name) = code.rev.as_deref().and_then(|rev| rev.strip_prefix(own))
    {
        let restored = Repo::open(dir)?;
        if restored.working_tree_id()? != code.tree {
            restored.restore_checkpoint(traces.execution, name)?;
        }
    }
    Ok(())
}

/// Where the work of a merged branch is: the remote default branch when it is ahead of the
/// repository (a pull request merged upstream), else the branch checked out there.
fn merged_into(git: &Repo) -> Result<&'static str, WorkspaceError> {
    const REMOTE: &str = "refs/remotes/origin/HEAD";
    let ahead = git.resolve(REMOTE)?.is_some() && git.is_ancestor("HEAD", REMOTE)?;
    Ok(if ahead { REMOTE } else { "HEAD" })
}

/// A checkpoint created or restored in one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    pub repo: String,
    pub git_ref: String,
}

/// The worktrees to create: one per repository, all on the same new branch.
#[derive(Debug, Clone)]
pub struct WorktreeSet<'a> {
    /// One folder per repository goes below it.
    pub dir: &'a Path,
    pub branch: &'a str,
    /// Commit each repository starts from; absent: its `HEAD`.
    pub bases: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct Workspace {
    mode: WorkspaceMode,
    repos: Vec<RepoWorkspace>,
    /// Working directory when no repository is selected.
    scratch_dir: PathBuf,
}

impl Workspace {
    /// Prepares the workspace: selects the repositories (all when `selected` is
    /// `None`) and, in worktree mode, creates the worktrees of `set` (then runs the
    /// repository's `setup` command there).
    /// `run_dir` holds the scratch folder used when no repository is selected.
    ///
    /// On failure, every worktree and branch this call created is removed again, as
    /// are the worktree folders left empty: a failed start leaves nothing behind in the
    /// user's repositories.
    pub fn prepare(
        mode: WorkspaceMode,
        repos: &[RepoConfig],
        selected: Option<&[String]>,
        set: &WorktreeSet<'_>,
        run_dir: &Path,
    ) -> Result<Self, WorkspaceError> {
        if let Some(selected) = selected
            && let Some(unknown) = selected
                .iter()
                .find(|n| !repos.iter().any(|r| &r.name == *n))
        {
            return Err(WorkspaceError::UnknownRepo(unknown.clone()));
        }
        let mut created: Vec<CreatedWorktree> = Vec::new();
        let result = Self::prepare_inner(mode, repos, selected, set, run_dir, &mut created);
        if result.is_err() {
            for c in created.iter().rev() {
                c.undo();
            }
        }
        result
    }

    fn prepare_inner(
        mode: WorkspaceMode,
        repos: &[RepoConfig],
        selected: Option<&[String]>,
        set: &WorktreeSet<'_>,
        run_dir: &Path,
        created: &mut Vec<CreatedWorktree>,
    ) -> Result<Self, WorkspaceError> {
        let mut out = Vec::new();
        for repo in repos {
            if selected.is_some_and(|s| !s.contains(&repo.name)) {
                continue;
            }
            let source = PathBuf::from(&repo.path);
            let (workdir, branch) = match mode {
                WorkspaceMode::CurrentBranch => (source.clone(), None),
                WorkspaceMode::Worktree => {
                    let git = Repo::open(&source)?;
                    let dir = set.dir.join(&repo.name);
                    let branch = set.branch.to_owned();
                    let base = set.bases.get(&repo.name).map_or("HEAD", String::as_str);
                    let branch_existed = git.resolve(&format!("refs/heads/{branch}"))?.is_some();
                    let attempt = git.create_worktree(&dir, &branch, base);
                    // Recorded before checking the result: `git worktree add` may fail
                    // after creating the branch (a checkout error, a path too long...).
                    created.push(CreatedWorktree {
                        source: source.clone(),
                        dir: dir.clone(),
                        branch: (!branch_existed).then(|| branch.clone()),
                    });
                    attempt?;
                    run_setup(repo, &dir)?;
                    (dir, Some(branch))
                }
            };
            out.push(RepoWorkspace {
                name: repo.name.clone(),
                source,
                workdir,
                branch,
                checks: repo.checks.clone(),
            });
        }
        let scratch_dir = run_dir.join("workspace");
        std::fs::create_dir_all(&scratch_dir).map_err(|e| WorkspaceError::io(&scratch_dir, e))?;
        Ok(Self {
            mode,
            repos: out,
            scratch_dir,
        })
    }

    /// Reopens the workspace an interrupted execution prepared (its `WorkspacePrepared`
    /// record), to resume it. Nothing is created: every working directory must still be
    /// there. `repos` is the frozen configuration of the execution (sources and checks).
    pub fn reopen(
        record: &honeypot_core::projection::WorkspaceRecord,
        repos: &[RepoConfig],
        run_dir: &Path,
    ) -> Result<Self, WorkspaceError> {
        let mode = match record.mode {
            honeypot_core::WorkMode::Worktree => WorkspaceMode::Worktree,
            honeypot_core::WorkMode::CurrentBranch => WorkspaceMode::CurrentBranch,
        };
        let mut out = Vec::new();
        for repo in &record.repos {
            let config = repos
                .iter()
                .find(|r| r.name == repo.name)
                .ok_or_else(|| WorkspaceError::UnknownRepo(repo.name.clone()))?;
            if !repo.workdir.is_dir() {
                return Err(WorkspaceError::Invalid(format!(
                    "the working directory of repository {:?} is gone: {}",
                    repo.name,
                    repo.workdir.display()
                )));
            }
            out.push(RepoWorkspace {
                name: repo.name.clone(),
                source: PathBuf::from(&config.path),
                workdir: repo.workdir.clone(),
                branch: match mode {
                    WorkspaceMode::Worktree => repo.branch.clone(),
                    WorkspaceMode::CurrentBranch => None,
                },
                checks: config.checks.clone(),
            });
        }
        let scratch_dir = run_dir.join("workspace");
        std::fs::create_dir_all(&scratch_dir).map_err(|e| WorkspaceError::io(&scratch_dir, e))?;
        Ok(Self {
            mode,
            repos: out,
            scratch_dir,
        })
    }

    /// Creates again the worktrees of `record` whose folder is gone (its task was closed, for
    /// example) or was emptied, at the same place, on the same branch and with the code the
    /// history still holds. A folder that keeps files is left as it is. A branch that is gone too was
    /// merged: it starts again from where its work went. A repository that cannot be opened
    /// is left out: [`Self::reopen`] then says that its folder is missing.
    ///
    /// On failure, what this call created is removed again.
    pub fn restore_dirs(
        record: &honeypot_core::projection::WorkspaceRecord,
        repos: &[RepoConfig],
        traces: Traces<'_>,
    ) -> Result<(), WorkspaceError> {
        if record.mode != honeypot_core::WorkMode::Worktree {
            return Ok(());
        }
        let mut created = Vec::new();
        for repo in record.repos.iter().filter(|r| is_free(&r.workdir)) {
            let (Some(branch), Some(config)) = (
                repo.branch.as_ref(),
                repos.iter().find(|c| c.name == repo.name),
            ) else {
                continue;
            };
            let source = PathBuf::from(&config.path);
            let Ok(git) = Repo::open(&source) else {
                continue;
            };
            let restored = restore_dir(&git, config, &repo.workdir, branch, traces, &mut created);
            // Emptied, and its code is nowhere: whoever asks for the code is told.
            if let Err(WorkspaceError::CodeLost(_)) = restored {
                continue;
            }
            if let Err(e) = restored {
                created.iter().rev().for_each(CreatedWorktree::undo);
                return Err(e);
            }
        }
        Ok(())
    }

    /// Removes the worktrees and `hp/` branches of a workspace whose execution never
    /// started (a later start step failed). Best effort: errors are only traced.
    pub fn discard(&self) {
        self.created().for_each(|created| created.undo());
    }

    /// Removes the worktree folders and keeps their branches. Best effort.
    pub fn remove_dirs(&self) {
        self.created().for_each(|created| created.remove_dir());
    }

    /// The worktrees of this workspace; none when it works in the repositories themselves.
    fn created(&self) -> impl Iterator<Item = CreatedWorktree> + '_ {
        self.repos
            .iter()
            .rev()
            .filter(|_| self.mode == WorkspaceMode::Worktree)
            .map(|repo| CreatedWorktree {
                source: repo.source.clone(),
                dir: repo.workdir.clone(),
                branch: repo.branch.clone(),
            })
    }

    pub fn mode(&self) -> WorkspaceMode {
        self.mode
    }

    pub fn repos(&self) -> &[RepoWorkspace] {
        &self.repos
    }

    pub fn repo(&self, name: &str) -> Result<&RepoWorkspace, WorkspaceError> {
        self.repos
            .iter()
            .find(|r| r.name == name)
            .ok_or_else(|| WorkspaceError::UnknownRepo(name.to_owned()))
    }

    /// Default working directory: the first selected repository, else a scratch folder.
    pub fn default_dir(&self) -> PathBuf {
        self.repos
            .first()
            .map_or_else(|| self.scratch_dir.clone(), |r| r.workdir.clone())
    }

    /// Working directory for an optional repository name.
    pub fn dir_for(&self, repo: Option<&str>) -> Result<PathBuf, WorkspaceError> {
        match repo {
            Some(name) => Ok(self.repo(name)?.workdir.clone()),
            None => Ok(self.default_dir()),
        }
    }

    /// Snapshots every selected repository before `step`.
    pub fn checkpoint(&self, execution: &str, step: &str) -> Result<Vec<RepoRef>, WorkspaceError> {
        let mut refs = Vec::new();
        for repo in &self.repos {
            let checkpoint = Repo::open(&repo.workdir)?.create_checkpoint(execution, step)?;
            refs.push(RepoRef {
                repo: repo.name.clone(),
                git_ref: checkpoint.reference,
            });
        }
        Ok(refs)
    }

    /// Restores every repository that has a checkpoint for `step`.
    /// Returns `(checkpoint, safety ref)` per restored repository.
    pub fn restore(
        &self,
        execution: &str,
        step: &str,
    ) -> Result<Vec<(RepoRef, String)>, WorkspaceError> {
        let mut restored = Vec::new();
        for repo in &self.repos {
            let git = Repo::open(&repo.workdir)?;
            let reference = Repo::checkpoint_ref(execution, step)?;
            if git.resolve(&reference)?.is_none() {
                continue;
            }
            let safety = git.restore_checkpoint(execution, step)?;
            restored.push((
                RepoRef {
                    repo: repo.name.clone(),
                    git_ref: reference,
                },
                safety,
            ));
        }
        Ok(restored)
    }
}
