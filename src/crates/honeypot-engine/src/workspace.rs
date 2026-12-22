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
use crate::error::EngineError;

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
        if let Some(set) = self.dir.parent() {
            remove_empty_worktree_dirs(set);
        }
    }
}

/// Removes the folder of a worktree set (`worktrees/<name>`), then `worktrees`, each
/// only when it is empty.
pub(crate) fn remove_empty_worktree_dirs(set: &Path) {
    // `remove_dir` refuses a folder that still holds something.
    let _ = std::fs::remove_dir(set);
    if let Some(worktrees) = set.parent() {
        let _ = std::fs::remove_dir(worktrees);
    }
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
    /// `None`) and, in worktree mode, creates one worktree per repository under
    /// `worktrees_dir`, on `branch` (then runs the repository's `setup` command there).
    /// `run_dir` holds the scratch folder used when no repository is selected.
    ///
    /// On failure, every worktree and `branch` this call created is removed again, as
    /// are the worktree folders left empty: a failed start leaves nothing behind in the
    /// user's repositories.
    pub fn prepare(
        mode: WorkspaceMode,
        repos: &[RepoConfig],
        selected: Option<&[String]>,
        worktrees_dir: &Path,
        branch: &str,
        run_dir: &Path,
    ) -> Result<Self, EngineError> {
        let set = WorktreeSet {
            dir: worktrees_dir,
            branch,
            bases: BTreeMap::new(),
        };
        Self::prepare_or_undo(mode, repos, selected, &set, run_dir)
    }

    /// [`Self::prepare`] in worktree mode, from chosen commits.
    pub fn prepare_worktrees(
        repos: &[RepoConfig],
        selected: Option<&[String]>,
        set: &WorktreeSet<'_>,
        run_dir: &Path,
    ) -> Result<Self, EngineError> {
        Self::prepare_or_undo(WorkspaceMode::Worktree, repos, selected, set, run_dir)
    }

    fn prepare_or_undo(
        mode: WorkspaceMode,
        repos: &[RepoConfig],
        selected: Option<&[String]>,
        set: &WorktreeSet<'_>,
        run_dir: &Path,
    ) -> Result<Self, EngineError> {
        if let Some(selected) = selected
            && let Some(unknown) = selected
                .iter()
                .find(|n| !repos.iter().any(|r| &r.name == *n))
        {
            return Err(EngineError::UnknownRepo(unknown.clone()));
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
    ) -> Result<Self, EngineError> {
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
                    if let Some(setup) = &repo.setup {
                        let out = run_shell_blocking(setup, &dir)?;
                        if !out.success() {
                            return Err(EngineError::Invalid(format!(
                                "setup command of repository {:?} failed: {}",
                                repo.name,
                                out.tail()
                            )));
                        }
                    }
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
        std::fs::create_dir_all(&scratch_dir).map_err(|e| EngineError::io(&scratch_dir, e))?;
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
    ) -> Result<Self, EngineError> {
        let mode = match record.mode {
            honeypot_core::WorkMode::Worktree => WorkspaceMode::Worktree,
            honeypot_core::WorkMode::CurrentBranch => WorkspaceMode::CurrentBranch,
        };
        let mut out = Vec::new();
        for repo in &record.repos {
            let config = repos
                .iter()
                .find(|r| r.name == repo.name)
                .ok_or_else(|| EngineError::UnknownRepo(repo.name.clone()))?;
            if !repo.workdir.is_dir() {
                return Err(EngineError::Invalid(format!(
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
        std::fs::create_dir_all(&scratch_dir).map_err(|e| EngineError::io(&scratch_dir, e))?;
        Ok(Self {
            mode,
            repos: out,
            scratch_dir,
        })
    }

    /// Removes the worktrees and `hp/` branches of a workspace whose execution never
    /// started (a later start step failed). Best effort: errors are only traced.
    pub fn discard(&self) {
        if self.mode != WorkspaceMode::Worktree {
            return;
        }
        for repo in self.repos.iter().rev() {
            CreatedWorktree {
                source: repo.source.clone(),
                dir: repo.workdir.clone(),
                branch: repo.branch.clone(),
            }
            .undo();
        }
    }

    pub fn mode(&self) -> WorkspaceMode {
        self.mode
    }

    pub fn repos(&self) -> &[RepoWorkspace] {
        &self.repos
    }

    pub fn repo(&self, name: &str) -> Result<&RepoWorkspace, EngineError> {
        self.repos
            .iter()
            .find(|r| r.name == name)
            .ok_or_else(|| EngineError::UnknownRepo(name.to_owned()))
    }

    /// Default working directory: the first selected repository, else a scratch folder.
    pub fn default_dir(&self) -> PathBuf {
        self.repos
            .first()
            .map_or_else(|| self.scratch_dir.clone(), |r| r.workdir.clone())
    }

    /// Working directory for an optional repository name.
    pub fn dir_for(&self, repo: Option<&str>) -> Result<PathBuf, EngineError> {
        match repo {
            Some(name) => Ok(self.repo(name)?.workdir.clone()),
            None => Ok(self.default_dir()),
        }
    }

    /// Snapshots every selected repository before `step`.
    pub fn checkpoint(&self, execution: &str, step: &str) -> Result<Vec<RepoRef>, EngineError> {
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
    ) -> Result<Vec<(RepoRef, String)>, EngineError> {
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

    /// Current diff of every repository against its base (`base_refs[repo]`, else `HEAD`).
    pub fn diff(&self, base_refs: &BTreeMap<String, String>) -> Result<String, EngineError> {
        let mut out = String::new();
        for repo in &self.repos {
            let base = base_refs.get(&repo.name).map_or("HEAD", String::as_str);
            let git = Repo::open(&repo.workdir)?;
            if git.head()?.is_none() && !base_refs.contains_key(&repo.name) {
                continue;
            }
            let diff = git.diff(base)?;
            if self.repos.len() > 1 {
                out.push_str(&format!("# repository: {}\n", repo.name));
            }
            out.push_str(&diff);
        }
        Ok(out)
    }
}
