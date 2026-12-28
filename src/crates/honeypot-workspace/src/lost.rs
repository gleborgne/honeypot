//! The code of a run whose worktree is gone: an agent or the human removed the folder, or Windows
//! left it empty. It is read in the Git history, from the repository the worktree came from.
//!
//! The files of that repository are never read in its place: another branch may be checked out
//! there. When the history does not hold the code either, that is said
//! ([`WorkspaceError::CodeLost`]).

use std::path::{Path, PathBuf};

use honeypot_core::RepoMark;
use honeypot_git::Repo;

use crate::error::WorkspaceError;
use crate::marks::{Place, start_checkpoint};

/// What is known of the code of a run, besides its folders.
#[derive(Debug, Clone, Copy)]
pub struct Traces<'a> {
    pub execution: &'a str,
    /// The last snapshots of its repositories, while no step changed the code since.
    pub marks: &'a [RepoMark],
}

/// A worktree that is gone, and where its code may still be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lost {
    execution: String,
    /// The branch it was on.
    branch: Option<String>,
    mark: Option<RepoMark>,
}

/// The code of a repository of a run, as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    pub tree: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    /// What holds it in the history; `None` when it was read in the files.
    pub(crate) rev: Option<String>,
}

impl Code {
    /// Names it: another name means that something changed.
    pub fn revision(&self) -> String {
        let head = self.head.as_deref().unwrap_or("none");
        format!("{}.{head}", self.tree)
    }
}

/// Whether Git still knows `dir` as a repository or a worktree. Looks at the files only: Git
/// itself would answer for a repository around an empty folder.
pub(crate) fn is_worktree(dir: &Path) -> bool {
    let link = dir.join(".git");
    if link.is_dir() {
        return true;
    }
    let Ok(text) = std::fs::read_to_string(&link) else {
        return false;
    };
    let target = text.trim().strip_prefix("gitdir:").map(str::trim);
    // An absolute path replaces `dir`.
    target.is_some_and(|target| dir.join(target).is_dir())
}

/// Whether a worktree can be created at `dir` without touching a file.
pub(crate) fn is_free(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => !dir.exists(),
    }
}

impl Place {
    /// The folder `workdir`, read as it is.
    pub fn here(repo: &str, workdir: &Path) -> Self {
        Self {
            repo: repo.to_owned(),
            workdir: workdir.to_path_buf(),
            lost: None,
        }
    }

    /// The worktree `workdir` made from `source`; its history when the folder is gone.
    pub fn of_worktree(
        repo: &str,
        source: &Path,
        workdir: &Path,
        branch: Option<&str>,
        traces: Traces<'_>,
    ) -> Self {
        if is_worktree(workdir) {
            return Self::here(repo, workdir);
        }
        let mark = traces.marks.iter().find(|mark| mark.repo == repo).cloned();
        let branch = match &mark {
            Some(mark) => mark.branch.clone(),
            None => branch.map(str::to_owned),
        };
        Self {
            repo: repo.to_owned(),
            workdir: PathBuf::from(source),
            lost: Some(Lost {
                execution: traces.execution.to_owned(),
                branch,
                mark,
            }),
        }
    }

    /// Its worktree is gone: its code is that of the history.
    pub fn is_lost(&self) -> bool {
        self.lost.is_some()
    }

    pub fn code(&self) -> Result<Code, WorkspaceError> {
        self.code_with(&Repo::open(&self.workdir)?)
    }

    /// [`Self::code`], read through `git`, opened at [`Self::workdir`].
    pub fn code_with(&self, git: &Repo) -> Result<Code, WorkspaceError> {
        match &self.lost {
            Some(lost) => lost.code(git, &self.repo),
            None => Ok(Code {
                tree: git.working_tree_id()?,
                head: git.head()?,
                branch: git.current_branch()?,
                rev: None,
            }),
        }
    }

    /// Unified diff between `base` (`HEAD` without one) and the code as it is now.
    pub fn diff(&self, git: &Repo, base: Option<&str>) -> Result<String, WorkspaceError> {
        if !self.is_lost() {
            return Ok(git.diff(base.unwrap_or("HEAD"))?);
        }
        let code = self.code_with(git)?;
        // `HEAD` is that of another folder.
        match base.or(code.head.as_deref()) {
            Some(base) => Ok(git.diff_between(base, &code.tree, &[])?),
            None => Ok(String::new()),
        }
    }
}

impl Lost {
    fn code(&self, git: &Repo, repo: &str) -> Result<Code, WorkspaceError> {
        let tip = match &self.branch {
            Some(branch) => git.resolve(&format!("refs/heads/{branch}"))?,
            None => None,
        };
        let (rev, head) = match (&self.mark, tip) {
            // Commits made after the snapshot, before the folder went.
            (Some(mark), Some(tip)) if mark.head.as_ref() != Some(&tip) => (tip.clone(), Some(tip)),
            (Some(mark), _) if git.resolve(&mark.git_ref)?.is_some() => {
                (mark.git_ref.clone(), mark.head.clone())
            }
            // Without a commit since its start, the work of the run was in the files only.
            (None, Some(tip)) if self.started_at(git)?.is_some_and(|start| start != tip) => {
                (tip.clone(), Some(tip))
            }
            _ => return Err(WorkspaceError::CodeLost(repo.to_owned())),
        };
        Ok(Code {
            tree: git.tree_of(&rev)?,
            head,
            branch: self.branch.clone(),
            rev: Some(rev),
        })
    }

    /// The commit the run started from.
    fn started_at(&self, git: &Repo) -> Result<Option<String>, WorkspaceError> {
        let start = Repo::checkpoint_ref(&self.execution, &start_checkpoint())?;
        Ok(git.resolve(&format!("{start}^"))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_is_told_by_its_link_to_the_repository() {
        let dir = tempfile::tempdir().expect("a folder");
        let (repo, work) = (dir.path().join("repo"), dir.path().join("work"));
        std::fs::create_dir_all(repo.join(".git/worktrees/work")).expect("the repository");
        std::fs::create_dir(&work).expect("the worktree");
        assert!(is_worktree(&repo));
        assert!(!is_worktree(&work) && is_free(&work));
        assert!(!is_worktree(&dir.path().join("missing")));
        assert!(is_free(&dir.path().join("missing")));

        let link = |to: &str| std::fs::write(work.join(".git"), format!("gitdir: {to}\n"));
        link("../repo/.git/worktrees/work").expect("a relative link");
        assert!(is_worktree(&work) && !is_free(&work));
        let absolute = repo.join(".git/worktrees/work");
        link(&absolute.display().to_string()).expect("an absolute link");
        assert!(is_worktree(&work));
        // Pruned: Git forgot the worktree.
        std::fs::remove_dir(absolute).expect("pruned");
        assert!(!is_worktree(&work));
    }
}
