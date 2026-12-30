//! What a human does with the work of a directory: commit it, push it, merge it into the main
//! branch. With their own git identity, hooks and credentials, and never by force.

use std::path::Path;
use std::process::Output;
use std::time::Duration;

use crate::{GitError, Merge, Repo};

/// Hooks may build and test.
const COMMIT_LIMIT: Duration = Duration::from_secs(10 * 60);
const PUSH_LIMIT: Duration = Duration::from_secs(2 * 60);

/// Why nothing was done.
#[derive(Debug, thiserror::Error)]
pub enum ActionError {
    #[error("the commit message is empty")]
    EmptyMessage,
    #[error("nothing to commit")]
    NothingToCommit,
    #[error("git does not know who commits: set user.name and user.email")]
    NoIdentity,
    #[error("files still have conflicts: {}", .0.join(", "))]
    ConflictedFiles(Vec<String>),
    /// A hook said no, or git itself.
    #[error("the commit was refused: {0}")]
    CommitRefused(String),
    #[error("no branch is checked out")]
    DetachedHead,
    #[error("the repository has no remote")]
    NoRemote,
    #[error("the remote refused the push: {0}")]
    PushRejected(String),
    #[error("the push failed: {0}")]
    PushFailed(String),
    #[error("the online repository did not give the commits: {0}")]
    FetchFailed(String),
    #[error("git did not finish in {} s", .0.as_secs())]
    TimedOut(Duration),
    #[error("some changes are not committed")]
    UncommittedChanges,
    #[error("no main branch to merge into")]
    NoMain,
    #[error("the main branch is the current one")]
    OnMain,
    /// The main branch is checked out in this directory, with uncommitted changes.
    #[error("the main branch has uncommitted changes in {0}")]
    TargetDirty(String),
    #[error(transparent)]
    Git(#[from] GitError),
}

type ActionResult<T> = std::result::Result<T, ActionError>;

impl Repo {
    /// Commits everything that is not committed, new files included.
    pub fn commit_all(&self, message: &str) -> ActionResult<()> {
        if message.trim().is_empty() {
            return Err(ActionError::EmptyMessage);
        }
        if !self.has_uncommitted_changes()? {
            return Err(ActionError::NothingToCommit);
        }
        let conflicts = self.conflicted_files()?;
        if !conflicts.is_empty() {
            return Err(ActionError::ConflictedFiles(conflicts));
        }
        self.require_identity()?;
        self.git().args(["add", "-A"]).run()?;
        let out = self
            .git()
            .args(["commit", "--quiet", "-F", "-"])
            .input(message.as_bytes().to_vec())
            .output_within(COMMIT_LIMIT)?
            .ok_or(ActionError::TimedOut(COMMIT_LIMIT))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(ActionError::CommitRefused(said(&out)))
        }
    }

    /// Pushes the current branch under its own name, and follows it from now on.
    pub fn push_branch(&self) -> ActionResult<()> {
        self.push_within(PUSH_LIMIT)
    }

    /// Pushes `commit` to `branch`, and has the local branch follow the one of the remote.
    pub(crate) fn push_ref(&self, branch: &str, commit: &str) -> ActionResult<()> {
        let remote = self.remote_of(branch)?.ok_or(ActionError::NoRemote)?;
        self.push(
            &remote,
            &format!("{commit}:refs/heads/{branch}"),
            PUSH_LIMIT,
        )?;
        // A comfort for later: the commits are online whatever it answers.
        let _ = self
            .git()
            .args(["branch", "--quiet", "--set-upstream-to"])
            .args([&format!("{remote}/{branch}"), branch])
            .output()?;
        Ok(())
    }

    fn push_within(&self, limit: Duration) -> ActionResult<()> {
        let branch = self.current_branch()?.ok_or(ActionError::DetachedHead)?;
        let remote = self.remote_of(&branch)?.ok_or(ActionError::NoRemote)?;
        let refs = format!("refs/heads/{branch}:refs/heads/{branch}");
        self.push(&remote, &refs, limit)
    }

    fn push(&self, remote: &str, refs: &str, limit: Duration) -> ActionResult<()> {
        let out = self
            .without_questions()
            .args(["push", "--porcelain", "--set-upstream"])
            .args([remote, refs])
            .output_within(limit)?
            .ok_or(ActionError::TimedOut(limit))?;
        if out.status.success() {
            return Ok(());
        }
        let refused = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.strip_prefix('!'))
            .map(|l| l.trim().replace('\t', " "))
            .collect::<Vec<_>>()
            .join("\n");
        Err(if refused.is_empty() {
            ActionError::PushFailed(said(&out))
        } else {
            ActionError::PushRejected(refused)
        })
    }

    /// Merges the current branch into the main one: where that one is checked out, else
    /// without touching any directory. A conflict changes nothing.
    pub fn merge_into_main(&self) -> ActionResult<Merge> {
        let branch = self.current_branch()?.ok_or(ActionError::DetachedHead)?;
        let bases = self.bases()?;
        if bases.is_main(Some(&branch)) {
            return Err(ActionError::OnMain);
        }
        let main = bases.main.ok_or(ActionError::NoMain)?;
        let source = format!("refs/heads/{branch}");
        let target = format!("refs/heads/{main}");
        // The main branch, or the one of the remote when it was never checked out here.
        let start = bases.main_refs.first().ok_or(ActionError::NoMain)?;
        if self.resolve(&source)?.is_none() {
            return Err(ActionError::NothingToCommit);
        }
        if self.has_uncommitted_changes()? {
            return Err(ActionError::UncommittedChanges);
        }
        if let Some(place) = self.checked_out_at(&main)? {
            if place.has_uncommitted_changes()? {
                let dir = place.root().display().to_string();
                return Err(ActionError::TargetDirty(dir));
            }
            if !self.is_ancestor(start, &source)? && !self.is_ancestor(&source, start)? {
                self.require_identity()?;
            }
            return Ok(place.merge(&source)?);
        }
        self.merge_apart(&branch, &source, start, &target)
    }

    /// Merges `source` into the branch `target`, checked out nowhere. `start` is where that
    /// branch is, or begins when it does not exist yet.
    fn merge_apart(
        &self,
        branch: &str,
        source: &str,
        start: &str,
        target: &str,
    ) -> ActionResult<Merge> {
        let missing = |what: &str| GitError::Parse(format!("{what} has no commit"));
        let theirs = self.resolve(source)?.ok_or_else(|| missing(source))?;
        let ours = self.resolve(start)?.ok_or_else(|| missing(start))?;
        if self.is_ancestor(&theirs, &ours)? {
            return Ok(Merge::UpToDate);
        }
        let commit = if self.is_ancestor(&ours, &theirs)? {
            theirs
        } else {
            self.require_identity()?;
            let out = self
                .git()
                .args(["merge-tree", "--write-tree", "--name-only", "-z"])
                .args(["--no-messages", &ours, &theirs])
                .output()?;
            let text = String::from_utf8_lossy(&out.stdout);
            let mut lines = text
                .split('\0')
                .filter(|l| !l.is_empty())
                .map(str::to_owned);
            let tree = lines.next();
            match (out.status.code(), tree) {
                (Some(0), Some(tree)) => self
                    .git()
                    .args(["commit-tree", &tree, "-p", &ours, "-p", &theirs])
                    .args(["-m", &format!("Merge branch '{branch}'")])
                    .text()?,
                (Some(1), Some(_)) => {
                    return Ok(Merge::Conflict {
                        files: lines.collect(),
                    });
                }
                (code, _) => {
                    return Err(ActionError::Git(GitError::CommandFailed {
                        args: "merge-tree".to_owned(),
                        code,
                        stderr: said(&out),
                    }));
                }
            }
        };
        // Only if the branch is still where it was read: a commit made meanwhile is kept.
        let expected = if start == target {
            ours
        } else {
            "0".repeat(ours.len())
        };
        self.git()
            .args(["update-ref", "-m", &format!("merge {branch}")])
            .args([target, &commit, &expected])
            .run()?;
        Ok(Merge::Merged { commit })
    }

    /// The directory where a branch is checked out.
    fn checked_out_at(&self, branch: &str) -> ActionResult<Option<Repo>> {
        let found = self
            .list_worktrees()?
            .into_iter()
            .find(|w| !w.bare && w.branch.as_deref() == Some(branch) && Path::is_dir(&w.path));
        Ok(match found {
            Some(worktree) => Some(Repo::open(worktree.path)?),
            None => None,
        })
    }

    fn conflicted_files(&self) -> ActionResult<Vec<String>> {
        let raw = self
            .git()
            .args(["diff", "--name-only", "--diff-filter=U", "-z"])
            .run()?
            .stdout;
        Ok(String::from_utf8_lossy(&raw)
            .split('\0')
            .filter(|f| !f.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// The remote a branch goes to: its own, else `origin`, else the first one.
    fn remote_of(&self, branch: &str) -> ActionResult<Option<String>> {
        let known = self.git().arg("remote").text()?;
        let own = self
            .git()
            .args(["config", "--get"])
            .arg(format!("branch.{branch}.remote"))
            .output()?;
        let own = String::from_utf8_lossy(&own.stdout).trim().to_owned();
        Ok([own.as_str(), "origin"]
            .into_iter()
            .find(|name| known.lines().any(|r| r == *name))
            .or_else(|| known.lines().next())
            .map(str::to_owned))
    }

    /// The URL of the remote a branch goes to (`None`: a new branch), rewritten as git does
    /// (`insteadOf`). `None` without a remote. It may hold a password: never show it.
    pub fn remote_url(&self, branch: Option<&str>) -> ActionResult<Option<String>> {
        let Some(remote) = self.remote_of(branch.unwrap_or_default())? else {
            return Ok(None);
        };
        let url = self.git().args(["remote", "get-url"]).arg(remote).text()?;
        Ok(Some(url))
    }

    /// Git would make up an identity from the machine: ask for a real one instead.
    fn require_identity(&self) -> ActionResult<()> {
        for who in ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"] {
            let out = self
                .git()
                .args(["-c", "user.useConfigOnly=true", "var", who])
                .output()?;
            if !out.status.success() {
                return Err(ActionError::NoIdentity);
            }
        }
        Ok(())
    }
}

/// What a failed command said, without the rest of a long log.
fn said(out: &Output) -> String {
    const MAX_LINES: usize = 40;
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let text = if stderr.trim().is_empty() {
        stdout
    } else {
        stderr
    };
    let lines: Vec<&str> = text.trim().lines().collect();
    lines[lines.len().saturating_sub(MAX_LINES)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git").arg("-C").arg(dir).args(args).output();
        assert!(out.unwrap().status.success(), "git {args:?}");
    }

    #[test]
    fn a_push_that_hangs_is_killed_with_its_children() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, bare) = (dir.path().join("repo"), dir.path().join("bare"));
        std::fs::create_dir_all(&repo).unwrap();
        git(dir.path(), &["init", "-q", "--bare", "bare"]);
        git(&repo, &["init", "-q", "-b", "main"]);
        let cfg = repo.join(".git/config");
        let mut text = std::fs::read_to_string(&cfg).unwrap();
        text.push_str(&format!(
            "\n[user]\n\tname = Test\n\temail = test@example.com\n[remote \"origin\"]\n\turl = {}\n",
            bare.to_string_lossy().replace('\\', "/")
        ));
        std::fs::write(&cfg, text).unwrap();
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let hook = repo.join(".git/hooks/pre-push");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, "#!/bin/sh\nsleep 2\necho late > late.txt\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let started = std::time::Instant::now();
        let result = Repo::open(&repo)
            .unwrap()
            .push_within(Duration::from_secs(1));
        assert!(
            matches!(result, Err(ActionError::TimedOut(_))),
            "{result:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(2200));
        assert!(!repo.join("late.txt").exists(), "the hook went on");
    }
}
