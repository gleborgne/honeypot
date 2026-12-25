//! Git plumbing for HoneyPot, built on the `git` CLI (no libgit2).
//!
//! * **Checkpoints** are snapshots of the working tree (tracked + untracked,
//!   non-ignored files) stored under hidden refs `refs/honeypot/<execution>/<step>`.
//!   Creating one never moves `HEAD`, never touches the real index and never
//!   changes `git status`: it uses a temporary `GIT_INDEX_FILE`.
//! * **Restore** puts the working tree back to a checkpoint, after taking an
//!   automatic safety checkpoint so the restore itself can be undone.
//! * **Worktrees** and **diffs** support the "worktree" execution mode.
//! * **Places**: what git says about a directory where a task works ([`WorkState`]), its
//!   files, and what a human does there: commit, push, merge ([`ActionError`]).
//! * **Online**: a copy next to its online repository ([`LocalCopy`]): what is only here, what is
//!   missing, and bringing or sending one branch.
//!
//! Every command is run as `git -C <repo> ...`.

mod actions;
mod changes;
mod cmd;
mod error;
mod files;
mod online;
mod snapshots;
mod work_state;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tempfile::TempDir;

pub use actions::ActionError;
pub use changes::{CommitsSince, PathChange};
use cmd::Git;
pub use error::{GitError, Result};
pub use online::{Asked, Branch, LocalCopy, Online, Tip};
pub use work_state::{Change, ChangedPath, OwnCommit, WorkState};

/// Namespace of every hidden ref created by HoneyPot.
pub const CHECKPOINT_NAMESPACE: &str = "refs/honeypot";

/// Prefix of the step name of automatic safety checkpoints taken by
/// [`Repo::restore_checkpoint`].
pub const SAFETY_STEP_PREFIX: &str = "safety-";

/// Identity used for the (hidden) checkpoint commits, independent of user config.
const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "HoneyPot"),
    ("GIT_AUTHOR_EMAIL", "honeypot@localhost"),
    ("GIT_COMMITTER_NAME", "HoneyPot"),
    ("GIT_COMMITTER_EMAIL", "honeypot@localhost"),
];

/// A checkpoint stored in a hidden ref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    /// Full ref name, `refs/honeypot/<execution>/<step>`.
    pub reference: String,
    pub execution: String,
    pub step: String,
    /// Commit id the ref points to.
    pub commit: String,
    /// Commit time, seconds since the Unix epoch.
    pub created_at: i64,
}

impl Checkpoint {
    /// True for the automatic checkpoints taken before a restore.
    pub fn is_safety(&self) -> bool {
        self.step.starts_with(SAFETY_STEP_PREFIX)
    }
}

/// A worktree as reported by `git worktree list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub head: Option<String>,
    /// Short branch name (`hp/foo`), `None` when detached or bare.
    pub branch: Option<String>,
    pub bare: bool,
}

/// What [`Repo::merge`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Merge {
    /// The current branch already had every commit.
    UpToDate,
    /// The commit the current branch is on now.
    Merged { commit: String },
    /// Both sides changed these files: nothing was merged.
    Conflict { files: Vec<String> },
}

/// A git repository (or worktree) driven through the git CLI.
#[derive(Debug, Clone)]
pub struct Repo {
    root: PathBuf,
    /// Longest time one command may take.
    limit: Option<Duration>,
}

impl Repo {
    /// Opens the repository containing `path`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let out = Git::new(path)
            .args(["rev-parse", "--show-toplevel"])
            .output()?;
        if !out.status.success() {
            return Err(GitError::NotARepository(path.to_path_buf()));
        }
        let top = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if top.is_empty() {
            // Bare repository: no working tree to drive.
            return Err(GitError::NotARepository(path.to_path_buf()));
        }
        Ok(Self {
            root: PathBuf::from(top),
            limit: None,
        })
    }

    /// The same repository, where a command that takes longer than `limit` is killed
    /// ([`GitError::TimedOut`]).
    pub fn within(self, limit: Duration) -> Self {
        Self {
            limit: Some(limit),
            ..self
        }
    }

    /// Top-level directory of the working tree.
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn git(&self) -> Git {
        Git::new(&self.root).limited(self.limit)
    }

    /// Commit id of `HEAD`, `None` on a repository without commits.
    pub fn head(&self) -> Result<Option<String>> {
        self.resolve("HEAD")
    }

    /// Short name of the current branch, `None` when detached or unborn-less.
    pub fn current_branch(&self) -> Result<Option<String>> {
        let out = self
            .git()
            .args(["symbolic-ref", "--short", "-q", "HEAD"])
            .output()?;
        if out.status.success() {
            Ok(Some(
                String::from_utf8_lossy(&out.stdout).trim().to_string(),
            ))
        } else {
            Ok(None)
        }
    }

    /// Resolves a revision to a commit id; `None` if it does not exist.
    pub fn resolve(&self, rev: &str) -> Result<Option<String>> {
        let spec = format!("{rev}^{{commit}}");
        let out = self
            .git()
            .args(["rev-parse", "--verify", "--quiet"])
            .arg(spec)
            .output()?;
        if out.status.success() {
            Ok(Some(
                String::from_utf8_lossy(&out.stdout).trim().to_string(),
            ))
        } else {
            Ok(None)
        }
    }

    // ----- checkpoints -------------------------------------------------

    /// Full ref name of a checkpoint.
    pub fn checkpoint_ref(execution: &str, step: &str) -> Result<String> {
        validate_component(execution)?;
        validate_component(step)?;
        Ok(format!("{CHECKPOINT_NAMESPACE}/{execution}/{step}"))
    }

    /// Snapshots the working tree (tracked + untracked, non-ignored files)
    /// into `refs/honeypot/<execution>/<step>`.
    ///
    /// `HEAD`, the current index and `git status` are left untouched. The
    /// commit's parent is `HEAD` when there is one; a repository without any
    /// commit is supported. An existing ref with the same name is replaced.
    pub fn create_checkpoint(&self, execution: &str, step: &str) -> Result<Checkpoint> {
        let reference = Self::checkpoint_ref(execution, step)?;
        let tree = self.snapshot_tree()?;
        let mut commit = self.git().arg("commit-tree").arg(&tree);
        if let Some(head) = self.head()? {
            commit = commit.arg("-p").arg(head);
        }
        commit = commit
            .arg("-m")
            .arg(format!("honeypot checkpoint {execution}/{step}"));
        for (k, v) in IDENTITY {
            commit = commit.env(k, v);
        }
        let commit = commit.text()?;
        self.git()
            .arg("update-ref")
            .arg(&reference)
            .arg(&commit)
            .run()?;
        self.read_checkpoint(&reference)?
            .ok_or(GitError::CheckpointNotFound(reference))
    }

    /// Checkpoints of an execution, oldest first.
    pub fn list_checkpoints(&self, execution: &str) -> Result<Vec<Checkpoint>> {
        validate_component(execution)?;
        let prefix = format!("{CHECKPOINT_NAMESPACE}/{execution}/");
        let text = self
            .git()
            .args([
                "for-each-ref",
                "--format=%(refname)%09%(objectname)%09%(creatordate:unix)",
            ])
            .arg(&prefix)
            .text()?;
        let mut found = Vec::new();
        for line in text.lines().filter(|l| !l.is_empty()) {
            let mut parts = line.split('\t');
            let (Some(reference), Some(commit), Some(date)) =
                (parts.next(), parts.next(), parts.next())
            else {
                return Err(GitError::Parse(line.to_string()));
            };
            let created_at = date
                .parse()
                .map_err(|_| GitError::Parse(line.to_string()))?;
            found.push(Checkpoint {
                reference: reference.to_string(),
                execution: execution.to_string(),
                step: reference[prefix.len()..].to_string(),
                commit: commit.to_string(),
                created_at,
            });
        }
        found.sort_by(|a, b| (a.created_at, &a.reference).cmp(&(b.created_at, &b.reference)));
        Ok(found)
    }

    /// Deletes every checkpoint of an execution (safety checkpoints included).
    /// Returns how many refs were removed.
    pub fn delete_checkpoints(&self, execution: &str) -> Result<usize> {
        let checkpoints = self.list_checkpoints(execution)?;
        if checkpoints.is_empty() {
            return Ok(0);
        }
        let script: String = checkpoints
            .iter()
            .map(|c| format!("delete {}\n", c.reference))
            .collect();
        self.git()
            .args(["update-ref", "--stdin"])
            .input(script.into_bytes())
            .run()?;
        Ok(checkpoints.len())
    }

    /// Restores the working tree to a checkpoint and returns the ref of the
    /// safety checkpoint taken just before, so the restore can be undone with
    /// `restore_checkpoint(execution, <safety step>)`.
    ///
    /// Afterwards, tracked files match the checkpoint, files created since are
    /// removed, and ignored files are untouched. `HEAD` does not move; the
    /// index is reset to `HEAD` (staged-but-uncommitted state is not kept, the
    /// content stays in the working tree and in the safety checkpoint).
    ///
    /// **The caller must decide whether a restore is allowed.** This API has no
    /// `force` flag: the engine is responsible for refusing (or confirming) a
    /// restore while other executions run on the same branch.
    pub fn restore_checkpoint(&self, execution: &str, step: &str) -> Result<String> {
        let target_ref = Self::checkpoint_ref(execution, step)?;
        let target = self
            .resolve(&target_ref)?
            .ok_or_else(|| GitError::CheckpointNotFound(target_ref.clone()))?;
        let target_tree = self.tree_of(&target)?;

        let safety = self.create_safety_checkpoint(execution)?;
        let current_tree = self.tree_of(&safety.commit)?;

        let raw = self
            .git()
            .args(["diff-tree", "-r", "--name-status", "-z", "--no-renames"])
            .arg(&current_tree)
            .arg(&target_tree)
            .run()?
            .stdout;
        let changes = parse_name_status(&raw)?;

        // Removals first: files created after the checkpoint, and entries
        // that change type (file <-> directory).
        for (status, path) in &changes {
            if matches!(status, 'D' | 'T') {
                self.remove_path(path)?;
            }
        }
        let to_write: Vec<u8> = changes
            .iter()
            .filter(|(s, _)| matches!(s, 'A' | 'M' | 'T'))
            .flat_map(|(_, p)| p.bytes().chain(std::iter::once(0)))
            .collect();
        if !to_write.is_empty() {
            let idx = TempIndex::new()?;
            self.git()
                .env("GIT_INDEX_FILE", &idx.path)
                .arg("read-tree")
                .arg(&target_tree)
                .run()?;
            self.git()
                .env("GIT_INDEX_FILE", &idx.path)
                .args(["checkout-index", "-f", "-z", "--stdin"])
                .input(to_write)
                .run()?;
        }

        // Keep the real index coherent with the new working tree.
        if self.head()?.is_some() {
            self.git().args(["reset", "-q"]).run()?;
        } else {
            self.git().args(["read-tree", "--empty"]).run()?;
        }
        Ok(safety.reference)
    }

    fn create_safety_checkpoint(&self, execution: &str) -> Result<Checkpoint> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        loop {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let step = format!("{SAFETY_STEP_PREFIX}{nanos}-{n}");
            let reference = Self::checkpoint_ref(execution, &step)?;
            if self.resolve(&reference)?.is_none() {
                return self.create_checkpoint(execution, &step);
            }
        }
    }

    fn read_checkpoint(&self, reference: &str) -> Result<Option<Checkpoint>> {
        let text = self
            .git()
            .args([
                "for-each-ref",
                "--format=%(objectname)%09%(creatordate:unix)",
            ])
            .arg(reference)
            .text()?;
        let Some(line) = text.lines().next() else {
            return Ok(None);
        };
        let rest = reference
            .strip_prefix(&format!("{CHECKPOINT_NAMESPACE}/"))
            .unwrap_or(reference);
        let (execution, step) = rest.split_once('/').unwrap_or((rest, ""));
        let (commit, date) = line
            .split_once('\t')
            .ok_or_else(|| GitError::Parse(line.to_string()))?;
        Ok(Some(Checkpoint {
            reference: reference.to_string(),
            execution: execution.to_string(),
            step: step.to_string(),
            commit: commit.to_string(),
            created_at: date
                .parse()
                .map_err(|_| GitError::Parse(line.to_string()))?,
        }))
    }

    fn tree_of(&self, commit: &str) -> Result<String> {
        self.git()
            .arg("rev-parse")
            .arg(format!("{commit}^{{tree}}"))
            .text()
    }

    /// A throw-away copy of the index.
    fn copied_index(&self) -> Result<TempIndex> {
        let idx = TempIndex::new()?;
        let real = self
            .git()
            .args(["rev-parse", "--path-format=absolute", "--git-path", "index"])
            .text()?;
        let real = PathBuf::from(real);
        if real.is_file() {
            // Reuses the stat cache, so unchanged files are not re-hashed.
            fs::copy(&real, &idx.path)?;
        } else if self.head()?.is_some() {
            self.git()
                .env("GIT_INDEX_FILE", &idx.path)
                .args(["read-tree", "HEAD"])
                .run()?;
        }
        Ok(idx)
    }

    /// Writes a tree of the current working tree (tracked + untracked,
    /// non-ignored) using a throw-away index.
    fn snapshot_tree(&self) -> Result<String> {
        let idx = self.copied_index()?;
        self.git()
            .env("GIT_INDEX_FILE", &idx.path)
            .args(["add", "-A"])
            .run()?;
        self.git()
            .env("GIT_INDEX_FILE", &idx.path)
            .arg("write-tree")
            .text()
    }

    fn remove_path(&self, rel: &str) -> Result<()> {
        let full = self.root.join(rel);
        match fs::remove_file(&full) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        }
        // Prune parent directories left empty (never above the root).
        let mut dir = full.parent();
        while let Some(d) = dir {
            if d == self.root || fs::remove_dir(d).is_err() {
                break;
            }
            dir = d.parent();
        }
        Ok(())
    }

    // ----- worktrees and diff -------------------------------------------

    /// Short branch name of a task's worktree set: `hp/<task>/<name>`, with the
    /// unsafe characters of each component replaced by `-`.
    pub fn task_branch(task: &str, name: &str) -> String {
        format!("hp/{}/{}", branch_component(task), branch_component(name))
    }

    /// Creates `branch` from `base` and checks it out in a new worktree at `dir`.
    pub fn create_worktree(&self, dir: &Path, branch: &str, base: &str) -> Result<()> {
        if branch.starts_with('-') || base.starts_with('-') {
            return Err(GitError::InvalidName(format!("{branch} / {base}")));
        }
        self.git()
            .args(["check-ref-format", "--branch"])
            .arg(branch)
            .run()
            .map_err(|_| GitError::InvalidName(branch.to_string()))?;
        self.git()
            .args(["worktree", "add", "-b"])
            .arg(branch)
            .arg(dir)
            .arg(base)
            .run()?;
        Ok(())
    }

    /// Checks out the existing `branch` in a new worktree at `dir`.
    pub fn add_worktree(&self, dir: &Path, branch: &str) -> Result<()> {
        if branch.starts_with('-') {
            return Err(GitError::InvalidName(branch.to_string()));
        }
        self.git()
            .args(["worktree", "add"])
            .arg(dir)
            .arg(branch)
            .run()?;
        Ok(())
    }

    /// Lists every worktree of the repository (the main one included).
    pub fn list_worktrees(&self) -> Result<Vec<Worktree>> {
        let text = self
            .git()
            .args(["worktree", "list", "--porcelain"])
            .text()?;
        let mut out = Vec::new();
        let mut current: Option<Worktree> = None;
        for line in text.lines() {
            if let Some(path) = line.strip_prefix("worktree ") {
                out.extend(current.take());
                current = Some(Worktree {
                    path: PathBuf::from(path),
                    head: None,
                    branch: None,
                    bare: false,
                });
            } else if let Some(wt) = current.as_mut() {
                if let Some(head) = line.strip_prefix("HEAD ") {
                    wt.head = Some(head.to_string());
                } else if let Some(b) = line.strip_prefix("branch ") {
                    wt.branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
                } else if line == "bare" {
                    wt.bare = true;
                }
            }
        }
        out.extend(current);
        Ok(out)
    }

    /// Removes a worktree directory. With `force`, uncommitted changes are
    /// discarded. The branch is kept; see [`Repo::delete_branch`].
    pub fn remove_worktree(&self, dir: &Path, force: bool) -> Result<()> {
        let mut g = self.git().args(["worktree", "remove"]);
        if force {
            g = g.arg("--force");
        }
        g.arg(dir).run()?;
        Ok(())
    }

    /// Forgets the worktrees whose directory is gone (`git worktree prune`).
    pub fn prune_worktrees(&self) -> Result<()> {
        self.git().args(["worktree", "prune"]).run()?;
        Ok(())
    }

    /// Deletes a local branch (`git branch -D`).
    pub fn delete_branch(&self, branch: &str) -> Result<()> {
        if branch.starts_with('-') {
            return Err(GitError::InvalidName(branch.to_string()));
        }
        self.git().args(["branch", "-D"]).arg(branch).run()?;
        Ok(())
    }

    /// True when `ancestor` is reachable from `descendant` (`git merge-base
    /// --is-ancestor`): every commit of `ancestor` is already in `descendant`.
    pub fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool> {
        if ancestor.starts_with('-') || descendant.starts_with('-') {
            return Err(GitError::InvalidName(format!("{ancestor} / {descendant}")));
        }
        let out = self
            .git()
            .args(["merge-base", "--is-ancestor"])
            .arg(ancestor)
            .arg(descendant)
            .output()?;
        match out.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            code => Err(GitError::CommandFailed {
                args: format!("merge-base --is-ancestor {ancestor} {descendant}"),
                code,
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            }),
        }
    }

    /// Merges `rev` into the current branch. The merge is complete or not done at all: on a
    /// conflict it is aborted, and the working tree is as before. The caller checks first
    /// that everything is committed.
    pub fn merge(&self, rev: &str) -> Result<Merge> {
        if self.is_ancestor(rev, "HEAD")? {
            return Ok(Merge::UpToDate);
        }
        let out = self
            .git()
            .args(["merge", "--no-edit", "--quiet"])
            .arg(rev)
            .output()?;
        if out.status.success() {
            let commit = self.head()?.unwrap_or_default();
            return Ok(Merge::Merged { commit });
        }
        let raw = self
            .git()
            .args(["diff", "--name-only", "--diff-filter=U", "-z"])
            .run()?
            .stdout;
        let files: Vec<String> = raw
            .split(|b| *b == 0)
            .filter(|f| !f.is_empty())
            .map(|f| String::from_utf8_lossy(f).into_owned())
            .collect();
        // Fails when the merge never began, and there is nothing to undo then.
        let aborted = self.git().args(["merge", "--abort"]).run();
        if files.is_empty() {
            return Err(GitError::CommandFailed {
                args: format!("merge {rev}"),
                code: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            });
        }
        aborted?;
        Ok(Merge::Conflict { files })
    }

    /// Commits of `rev` that the current branch does not have.
    pub fn missing_commits(&self, rev: &str) -> Result<usize> {
        if rev.starts_with('-') {
            return Err(GitError::InvalidName(rev.to_string()));
        }
        let text = self
            .git()
            .args(["rev-list", "--count"])
            .arg(format!("HEAD..{rev}"))
            .text()?;
        text.parse()
            .map_err(|_| GitError::Parse(format!("rev-list --count: {text}")))
    }

    /// True when the working tree has uncommitted changes: modified, staged or
    /// untracked files (ignored files do not count).
    pub fn has_uncommitted_changes(&self) -> Result<bool> {
        let text = self.git().args(["status", "--porcelain"]).text()?;
        Ok(!text.trim().is_empty())
    }

    /// Commits of the local branch `branch` that no other branch, remote branch or tag
    /// holds: they would be lost with it. Local branches matching the glob `except`
    /// (`hp/<task>/*`) do not count as holding them.
    pub fn unmerged_commits(&self, branch: &str, except: &str) -> Result<usize> {
        let mut args = vec![
            "rev-list".to_owned(),
            "--count".to_owned(),
            format!("refs/heads/{branch}"),
            "--not".to_owned(),
            format!("--exclude={except}"),
            "--branches".to_owned(),
            "--remotes".to_owned(),
            "--tags".to_owned(),
        ];
        if self.head()?.is_some() {
            args.push("HEAD".to_owned());
        }
        let text = self.git().args(&args).text()?;
        text.parse()
            .map_err(|_| GitError::Parse(format!("rev-list --count: {text}")))
    }

    /// Id of the content of the working tree (tracked and untracked files, ignored ones
    /// excepted): it changes whenever a file changes. The repository is left as it is.
    pub fn working_tree_id(&self) -> Result<String> {
        self.snapshot_tree()
    }

    /// Unified diff of the working tree against `base` (any revision),
    /// including untracked, non-ignored files. Nothing in the repository is
    /// modified. Binary files appear as "Binary files differ".
    pub fn diff(&self, base: &str) -> Result<String> {
        if base.starts_with('-') {
            return Err(GitError::InvalidName(base.to_string()));
        }
        let tree = self.snapshot_tree()?;
        let out = self
            .git()
            .args(["diff", "--no-color", "--no-ext-diff", "--no-renames"])
            .arg(base)
            .arg(&tree)
            .arg("--")
            .run()?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Branch, uncommitted changes and distance to the upstream (`git status`). Read-only.
    pub fn status_summary(&self) -> Result<StatusSummary> {
        let out = self
            .git()
            .args([
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=normal",
            ])
            .run()?;
        Ok(StatusSummary::parse(&String::from_utf8_lossy(&out.stdout)))
    }
}

/// What `git status` says about a working tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusSummary {
    /// Short branch name, `None` when HEAD is detached.
    pub branch: Option<String>,
    /// Changed, staged and untracked entries.
    pub dirty: usize,
    /// Commits ahead of / behind the upstream, `None` without an upstream.
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
}

impl StatusSummary {
    fn parse(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.lines() {
            if let Some(head) = line.strip_prefix("# branch.head ") {
                out.branch = (head != "(detached)").then(|| head.to_owned());
            } else if let Some(ab) = line.strip_prefix("# branch.ab ") {
                let mut parts = ab.split_whitespace();
                out.ahead = parts
                    .next()
                    .and_then(|a| a.trim_start_matches('+').parse().ok());
                out.behind = parts
                    .next()
                    .and_then(|b| b.trim_start_matches('-').parse().ok());
            } else if !line.starts_with('#') && !line.trim().is_empty() {
                out.dirty += 1;
            }
        }
        out
    }
}

/// A temporary index file, deleted on drop.
struct TempIndex {
    _dir: TempDir,
    path: PathBuf,
}

impl TempIndex {
    fn new() -> Result<Self> {
        let dir = tempfile::Builder::new().prefix("honeypot-idx-").tempdir()?;
        let path = dir.path().join("index");
        Ok(Self { _dir: dir, path })
    }
}

/// Execution ids and step names become ref components: keep them boring.
fn validate_component(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && !name.ends_with(".lock")
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if ok {
        Ok(())
    } else {
        Err(GitError::InvalidName(name.to_string()))
    }
}

/// Parses `diff-tree --name-status -z` output into (status, path) pairs.
fn parse_name_status(raw: &[u8]) -> Result<Vec<(char, String)>> {
    let text = String::from_utf8_lossy(raw);
    let mut tokens = text.split('\0').filter(|t| !t.is_empty());
    let mut out = Vec::new();
    while let Some(status) = tokens.next() {
        let path = tokens
            .next()
            .ok_or_else(|| GitError::Parse(format!("missing path after {status}")))?;
        let c = status
            .chars()
            .next()
            .ok_or_else(|| GitError::Parse("empty status".to_string()))?;
        out.push((c, path.to_string()));
    }
    Ok(out)
}

/// One component of a branch name: ASCII letters, digits, `-` and `_`, never empty.
fn branch_component(slug: &str) -> String {
    let clean: String = slug
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let clean = clean.trim_matches('-');
    (if clean.is_empty() { "run" } else { clean }).to_owned()
}
