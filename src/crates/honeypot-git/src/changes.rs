//! What changed between two moments of a working tree: files, renames included, and commits.

use crate::work_state::{Change, OwnCommit, parse_commit, parse_numstat};
use crate::{GitError, Repo, Result};

/// A path that is not the same in two snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathChange {
    /// Relative to the root, with `/`.
    pub path: String,
    /// Its former path, for a rename.
    pub from: Option<String>,
    pub change: Change,
    /// Lines; 0 for a binary file.
    pub added: u32,
    pub removed: u32,
}

/// The commits made on a branch since a moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommitsSince {
    /// Newest first, as many as asked at most.
    pub commits: Vec<OwnCommit>,
    pub total: u32,
    /// The branch no longer holds the commit it was on: it was rebased, reset or switched.
    pub rewritten: bool,
}

impl Repo {
    /// The paths that differ between two revisions or trees, by path.
    pub fn changes_between(&self, from: &str, to: &str) -> Result<Vec<PathChange>> {
        for rev in [from, to] {
            if rev.starts_with('-') {
                return Err(GitError::InvalidName(rev.to_owned()));
            }
        }
        let read = |format: &str| -> Result<String> {
            let raw = self
                .git()
                .args(["diff-tree", "-r", "-z", "-M", format])
                .args(["--no-ext-diff", "--no-textconv"])
                .args([from, to])
                .arg("--")
                .run()?
                .stdout;
            Ok(String::from_utf8_lossy(&raw).into_owned())
        };
        let mut changes = parse_renames(&read("--name-status")?)?;
        if !changes.is_empty() {
            let counts = parse_numstat(&read("--numstat")?);
            for change in &mut changes {
                (change.added, change.removed) =
                    counts.get(&change.path).copied().unwrap_or_default();
            }
        }
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(changes)
    }

    /// Whether the content `rev` names (a commit, a tree) is still there: Git removes, weeks later,
    /// what [`Repo::working_tree_id`] wrote.
    pub fn holds_tree(&self, rev: &str) -> Result<bool> {
        let git = self.git().args(["rev-parse", "--verify", "--quiet"]);
        Ok(git
            .arg(format!("{rev}^{{tree}}"))
            .output()?
            .status
            .success())
    }

    /// The commits HEAD has and `base` does not, `most` of them described. `base` is `None`
    /// when there was no commit yet.
    pub fn commits_since(&self, base: Option<&str>, most: usize) -> Result<CommitsSince> {
        self.commits_up_to(self.head()?, base, most)
    }

    /// [`Self::commits_since`] for another tip than HEAD.
    pub fn commits_up_to(
        &self,
        head: Option<String>,
        base: Option<&str>,
        most: usize,
    ) -> Result<CommitsSince> {
        if head.as_deref() == base {
            return Ok(CommitsSince::default());
        }
        let rewritten = CommitsSince {
            rewritten: true,
            ..CommitsSince::default()
        };
        let Some(head) = head else {
            return Ok(rewritten);
        };
        if let Some(base) = base
            && (self.resolve(base)?.is_none() || !self.is_ancestor(base, &head)?)
        {
            return Ok(rewritten);
        }
        let raw = self
            .git()
            .args(["log", "-z", "--no-show-signature"])
            .arg("--format=%H%x1f%h%x1f%s%x1f%an%x1f%ct")
            .arg(&head)
            .args(base.map(|base| format!("^{base}")))
            .arg("--")
            .run()?
            .stdout;
        let text = String::from_utf8_lossy(&raw);
        let lines: Vec<&str> = text.split('\0').filter(|l| !l.is_empty()).collect();
        Ok(CommitsSince {
            commits: lines
                .iter()
                .take(most)
                .map(|line| parse_commit(line))
                .collect::<Result<_>>()?,
            total: u32::try_from(lines.len()).unwrap_or(u32::MAX),
            rewritten: false,
        })
    }

    /// Gives the checkpoint `from` of an execution a second name, which taking `from` again
    /// leaves alone. Returns its ref.
    pub fn keep_checkpoint(&self, execution: &str, from: &str, name: &str) -> Result<String> {
        let source = Self::checkpoint_ref(execution, from)?;
        let target = Self::checkpoint_ref(execution, name)?;
        let commit = self
            .resolve(&source)?
            .ok_or(GitError::CheckpointNotFound(source))?;
        self.git()
            .arg("update-ref")
            .arg(&target)
            .arg(&commit)
            .run()?;
        Ok(target)
    }
}

/// `diff-tree --name-status -z -M`: a rename is followed by its two paths.
fn parse_renames(text: &str) -> Result<Vec<PathChange>> {
    let mut tokens = text.split('\0').filter(|t| !t.is_empty());
    let mut out = Vec::new();
    while let Some(status) = tokens.next() {
        let mut path = || {
            tokens
                .next()
                .map(str::to_owned)
                .ok_or_else(|| GitError::Parse(format!("missing path after {status}")))
        };
        let (change, from) = match status.as_bytes().first() {
            Some(b'R') => (Change::Renamed, Some(path()?)),
            Some(b'A') => (Change::Added, None),
            Some(b'D') => (Change::Deleted, None),
            _ => (Change::Modified, None),
        };
        out.push(PathChange {
            path: path()?,
            from,
            change,
            added: 0,
            removed: 0,
        });
    }
    Ok(out)
}
