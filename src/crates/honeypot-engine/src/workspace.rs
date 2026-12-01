//! Where the agents of an execution work (spec §8): one directory per selected
//! repository, either the repository itself ("current branch" mode) or a dedicated
//! git worktree in the execution's data folder ("worktree" mode). Also the git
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
    /// One worktree (and branch `hp/<execution>`) per selected repository.
    Worktree,
    /// Agents work directly on the repository's current branch.
    CurrentBranch,
}

/// One selected repository, as the agents see it.
#[derive(Debug, Clone)]
pub struct RepoWorkspace {
    pub name: String,
    /// The repository declared in `projet.yaml`.
    pub source: PathBuf,
    /// Where agents work: `source`, or the worktree.
    pub workdir: PathBuf,
    /// Branch of the worktree (worktree mode).
    pub branch: Option<String>,
    /// Build/test commands for `run_check`.
    pub checks: BTreeMap<String, String>,
}

/// A checkpoint created or restored in one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    pub repo: String,
    pub git_ref: String,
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
    /// `exec_dir/worktrees/` (then runs the repository's `setup` command there).
    pub fn prepare(
        mode: WorkspaceMode,
        repos: &[RepoConfig],
        selected: Option<&[String]>,
        exec_dir: &Path,
        execution: &str,
    ) -> Result<Self, EngineError> {
        if let Some(selected) = selected
            && let Some(unknown) = selected
                .iter()
                .find(|n| !repos.iter().any(|r| &r.name == *n))
        {
            return Err(EngineError::UnknownRepo(unknown.clone()));
        }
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
                    let dir = exec_dir.join("worktrees").join(&repo.name);
                    let branch = Repo::worktree_branch(execution);
                    git.create_worktree(&dir, &branch, "HEAD")?;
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
        let scratch_dir = exec_dir.join("workspace");
        std::fs::create_dir_all(&scratch_dir).map_err(|e| EngineError::io(&scratch_dir, e))?;
        Ok(Self {
            mode,
            repos: out,
            scratch_dir,
        })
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
