//! What git says about a working tree: what is not committed, the commits the main branch does
//! not have, and which of them a remote has. Read-only, a handful of commands: starting one is
//! what takes time, so those that do not need each other run side by side.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::thread::{ScopedJoinHandle, scope};

use crate::bases::{Bases, Remotes};
use crate::place_state::Kept;
use crate::{GitError, Repo, Result};

/// Commits described in a [`WorkState`]; the counts cover all of them.
const MAX_COMMITS: usize = 50;
/// New files whose lines are counted; the others say 0.
const MAX_COUNTED: usize = 500;
/// Larger new files are not counted.
const MAX_COUNTED_BYTES: u64 = 2 * 1024 * 1024;

/// How a path changed since the last commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed,
    Conflicted,
}

/// A path that is not committed as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedPath {
    /// Relative to the root, with `/`.
    pub path: String,
    pub change: Change,
    /// Lines; 0 for a binary file.
    pub added: u32,
    pub removed: u32,
}

/// A commit the main branch does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnCommit {
    pub id: String,
    pub short: String,
    pub title: String,
    pub author: String,
    /// Commit time, seconds since the Unix epoch.
    pub at: i64,
    /// A remote has it.
    pub pushed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkState {
    /// The commit it is on; `None` before the first one.
    pub head: Option<String>,
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    /// Name of the main branch: the default one of the remote, else `main` or `master`.
    pub main: Option<String>,
    pub files: Vec<ChangedPath>,
    /// The commits the main branch does not have, newest first, 50 at most. On the main
    /// branch: those no remote has (none without a remote, where that would be the history).
    pub commits: Vec<OwnCommit>,
    pub unpushed: u32,
    pub pushed: u32,
    pub to_merge: u32,
    pub behind_main: u32,
    pub has_remote: bool,
}

/// The commits of a [`WorkState`].
#[derive(Debug, Clone, Default)]
pub(crate) struct Commits {
    described: Vec<OwnCommit>,
    unpushed: u32,
    pushed: u32,
    to_merge: u32,
    behind_main: u32,
}

/// All that [`Commits`] depend on: the same again is the same answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tips {
    head: String,
    on_main: bool,
    has_remote: bool,
    any_online: bool,
    /// The main branch, here and on the remote.
    main: Vec<String>,
    /// [`crate::bases::Refs::stamp`].
    refs: u64,
}

/// Lines added and removed, file by file.
pub(crate) type Lines = Vec<(u32, u32)>;

impl Repo {
    /// What git says about this working tree, read now. Read-only.
    pub fn work_state(&self) -> Result<WorkState> {
        Ok(self.look(None)?.0)
    }

    /// `kept`: what an earlier look may answer.
    pub(crate) fn look(&self, kept: Option<&Kept>) -> Result<(WorkState, Remotes)> {
        let known = kept.and_then(Kept::remotes);
        let (raw, refs, remotes) = scope(|scope| {
            let refs = scope.spawn(|| self.branch_tips());
            let remotes = match known {
                Some(known) => Ok(known),
                None => {
                    let read = scope.spawn(|| self.remotes());
                    let raw = self.read_status();
                    let remotes = joined(read).inspect(|read| {
                        kept.inspect(|kept| kept.keep_remotes(read));
                    });
                    return (raw, joined(refs), remotes);
                }
            };
            (self.read_status(), joined(refs), remotes)
        });
        let (raw, refs, remotes) = (raw?, refs?, remotes?);
        let bases = Bases::of(&remotes, &refs);
        let status = Status::parse(&raw)?;
        let mut state = WorkState {
            has_remote: bases.remote.is_some(),
            head: status.head,
            branch: status.branch,
            files: status.files,
            ..WorkState::default()
        };
        let tips = (state.head.clone()).map(|head| Tips {
            head,
            on_main: bases.is_main(state.branch.as_deref()),
            has_remote: state.has_remote,
            any_online: refs.any_online,
            main: (bases.main_refs.iter())
                .filter_map(|name| refs.commit(name).map(str::to_owned))
                .collect(),
            refs: refs.stamp,
        });
        let files = &state.files;
        let (lines, commits) = scope(|scope| {
            let commits = tips.map(|tips| scope.spawn(move || self.commits(tips, kept)));
            let born = commits.is_some();
            let lines = self.lines(files, &raw, born, kept);
            (lines, commits.map(joined).transpose())
        });
        for (file, (added, removed)) in state.files.iter_mut().zip(lines?) {
            (file.added, file.removed) = (added, removed);
        }
        let commits = commits?.unwrap_or_default();
        state.commits = commits.described;
        (state.unpushed, state.pushed) = (commits.unpushed, commits.pushed);
        (state.to_merge, state.behind_main) = (commits.to_merge, commits.behind_main);
        state.main = bases.main;
        Ok((state, remotes))
    }

    fn read_status(&self) -> Result<String> {
        let raw = self
            .git()
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args(["-c", "status.renames=true"])
            .args(["status", "--porcelain=v2", "--branch", "-z"])
            .arg("--untracked-files=all")
            .run()?
            .stdout;
        Ok(String::from_utf8_lossy(&raw).into_owned())
    }

    /// The lines of each file. `status`: what git said of them.
    fn lines(
        &self,
        files: &[ChangedPath],
        status: &str,
        born: bool,
        kept: Option<&Kept>,
    ) -> Result<Lines> {
        if files.is_empty() {
            return Ok(Lines::new());
        }
        // Before the files are read: one written meanwhile is another one next time.
        let seen = kept.and_then(|kept| kept.seen(&self.root, status, files));
        if let Some(known) = seen.and_then(|seen| kept?.lines(seen)) {
            return Ok(known);
        }
        let mut counts = HashMap::new();
        if born {
            let raw = self
                .git()
                .env("GIT_OPTIONAL_LOCKS", "0")
                .args(["diff", "--numstat", "-z", "-M", "--no-ext-diff"])
                .args(["--no-textconv", "HEAD", "--"])
                .run()?
                .stdout;
            counts = parse_numstat(&String::from_utf8_lossy(&raw));
        }
        let mut budget = MAX_COUNTED;
        let lines: Lines = files
            .iter()
            .map(|file| {
                if let Some(counted) = counts.get(&file.path) {
                    *counted
                } else if file.change == Change::Added && budget > 0 {
                    budget -= 1;
                    (lines_of(&self.root.join(&file.path)), 0)
                } else {
                    (0, 0)
                }
            })
            .collect();
        if let (Some(kept), Some(seen)) = (kept, seen) {
            kept.keep_lines(seen, &lines);
        }
        Ok(lines)
    }

    fn commits(&self, tips: Tips, kept: Option<&Kept>) -> Result<Commits> {
        if tips.on_main && !tips.has_remote {
            return Ok(Commits::default());
        }
        if let Some(known) = kept.and_then(|kept| kept.commits(&tips)) {
            return Ok(known);
        }
        let commits = self.read_commits(&tips)?;
        if let Some(kept) = kept {
            kept.keep_commits(tips, &commits);
        }
        Ok(commits)
    }

    fn read_commits(&self, tips: &Tips) -> Result<Commits> {
        let Tips { head, on_main, .. } = tips;
        let mut log = self
            .git()
            .args(["log", "-z", "--no-show-signature", "--left-right"])
            .arg("--format=%m%H%x1f%h%x1f%s%x1f%an%x1f%ct");
        log = if *on_main {
            log.args([head, "--not", "--remotes"])
        } else if tips.main.is_empty() {
            log.arg(head)
        } else {
            // What one side has and the other has not: `>` for ours, `<` for theirs.
            log.args(tips.main.iter().map(|main| format!("{main}...{head}")))
        };
        let raw = log.arg("--").run()?.stdout;
        let text = String::from_utf8_lossy(&raw);
        let records = text.split('\0').filter(|l| !l.is_empty());
        let (theirs, own): (Vec<&str>, Vec<&str>) = records.partition(|l| l.starts_with('<'));
        let own_count = count(own.len());

        let mut only_here = None;
        if !own.is_empty() && !on_main && tips.any_online {
            let ids = self
                .git()
                .args(["rev-list", head, "--not", "--remotes"])
                .args(&tips.main)
                .arg("--")
                .text()?;
            only_here = Some(ids.lines().map(str::to_owned).collect::<HashSet<_>>());
        }
        let unpushed = only_here.as_ref().map_or(own_count, |ids| count(ids.len()));
        let described = own
            .iter()
            .take(MAX_COMMITS)
            .map(|line| {
                let mut commit = parse_commit(line.get(1..).unwrap_or_default())?;
                commit.pushed = (only_here.as_ref()).is_some_and(|ids| !ids.contains(&commit.id));
                Ok(commit)
            })
            .collect::<Result<_>>()?;
        Ok(Commits {
            described,
            unpushed,
            pushed: own_count.saturating_sub(unpushed),
            to_merge: if *on_main { 0 } else { own_count },
            behind_main: count(theirs.len()),
        })
    }
}

fn joined<T>(thread: ScopedJoinHandle<'_, T>) -> T {
    (thread.join()).unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

pub(crate) fn parse_commit(line: &str) -> Result<OwnCommit> {
    let mut parts = line.split('\u{1f}');
    let mut next = || {
        parts
            .next()
            .map(str::to_owned)
            .ok_or_else(|| GitError::Parse(line.to_owned()))
    };
    Ok(OwnCommit {
        id: next()?,
        short: next()?,
        title: next()?,
        author: next()?,
        at: next()?
            .parse()
            .map_err(|_| GitError::Parse(line.to_owned()))?,
        pushed: false,
    })
}

/// `git status --porcelain=v2 --branch -z`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Status {
    branch: Option<String>,
    /// `None` before the first commit.
    head: Option<String>,
    files: Vec<ChangedPath>,
}

impl Status {
    fn parse(text: &str) -> Result<Self> {
        let mut out = Self::default();
        let mut records = text.split('\0').filter(|r| !r.is_empty());
        while let Some(record) = records.next() {
            let bad = || GitError::Parse(record.to_owned());
            let (kind, rest) = record.split_once(' ').ok_or_else(bad)?;
            match kind {
                "#" => {
                    if let Some(head) = rest.strip_prefix("branch.head ") {
                        out.branch = (head != "(detached)").then(|| head.to_owned());
                    } else if let Some(id) = rest.strip_prefix("branch.oid ") {
                        out.head = (id != "(initial)").then(|| id.to_owned());
                    }
                }
                "1" => {
                    let path = rest.splitn(8, ' ').nth(7).ok_or_else(bad)?;
                    let change = match rest.as_bytes() {
                        // Staged as new, then removed: nothing is left of it.
                        [b'A', b'D', ..] => continue,
                        [b'A', ..] | [_, b'A', ..] => Change::Added,
                        [b'D', ..] | [_, b'D', ..] => Change::Deleted,
                        _ => Change::Modified,
                    };
                    out.push(path, change);
                }
                "2" => {
                    let path = rest.splitn(9, ' ').nth(8).ok_or_else(bad)?;
                    // The former path follows.
                    records.next();
                    let copied = rest.split(' ').nth(7).is_some_and(|s| s.starts_with('C'));
                    let change = match rest.as_bytes() {
                        [_, b'D', ..] => Change::Deleted,
                        _ if copied => Change::Added,
                        _ => Change::Renamed,
                    };
                    out.push(path, change);
                }
                "u" => {
                    let path = rest.splitn(10, ' ').nth(9).ok_or_else(bad)?;
                    out.push(path, Change::Conflicted);
                }
                "?" => {
                    // Its removal is staged, and the file is there again.
                    let path = rest.trim_end_matches('/');
                    match out.files.iter_mut().find(|f| f.path == path) {
                        Some(file) => file.change = Change::Modified,
                        None => out.push(path, Change::Added),
                    }
                }
                _ => {}
            }
        }
        out.files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    fn push(&mut self, path: &str, change: Change) {
        self.files.push(ChangedPath {
            path: path.to_owned(),
            change,
            added: 0,
            removed: 0,
        });
    }
}

/// `git diff --numstat -z`: the lines added and removed, by (new) path.
pub(crate) fn parse_numstat(text: &str) -> HashMap<String, (u32, u32)> {
    let mut out = HashMap::new();
    let mut records = text.split('\0');
    while let Some(record) = records.next() {
        let mut parts = record.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        // A rename: the former and the new path follow.
        let path = if path.is_empty() {
            records.next();
            records.next().unwrap_or_default()
        } else {
            path
        };
        // `-` for a binary file.
        let number = |n: &str| n.parse().unwrap_or(0);
        out.insert(path.to_owned(), (number(added), number(removed)));
    }
    out
}

/// Lines of a new file; 0 when it is binary, large, or not a regular file.
fn lines_of(path: &Path) -> u32 {
    let small = fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_COUNTED_BYTES);
    if !small {
        return 0;
    }
    let bytes = fs::read(path).unwrap_or_default();
    if bytes.is_empty() || bytes.iter().take(8000).any(|b| *b == 0) {
        return 0;
    }
    let ends = bytes.iter().filter(|b| **b == b'\n').count();
    count(ends + usize::from(bytes.last() != Some(&b'\n')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_records() {
        let text = "# branch.oid (initial)\0# branch.head topic\0\
            1 .M N... 100644 100644 100644 aa bb with space.txt\0\
            1 D. N... 100644 000000 000000 aa 00 back.txt\0\
            1 AD N... 000000 100644 000000 00 aa gone.txt\0\
            2 R. N... 100644 100644 100644 aa bb R100 new.txt\0old.txt\0\
            u UU N... 100644 100644 100644 100644 aa bb cc both.txt\0\
            ? back.txt\0? extra/file\0";
        let status = Status::parse(text).unwrap();
        assert_eq!(status.head, None);
        assert_eq!(status.branch.as_deref(), Some("topic"));
        let files: Vec<(&str, Change)> = status
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.change))
            .collect();
        assert_eq!(
            files,
            [
                ("back.txt", Change::Modified),
                ("both.txt", Change::Conflicted),
                ("extra/file", Change::Added),
                ("new.txt", Change::Renamed),
                ("with space.txt", Change::Modified),
            ]
        );
    }

    #[test]
    fn numstat_records() {
        let counts = parse_numstat("3\t1\ta b.txt\0-\t-\tlogo.png\x005\t0\t\0old.rs\0new.rs\0");
        assert_eq!(counts["a b.txt"], (3, 1));
        assert_eq!(counts["logo.png"], (0, 0));
        assert_eq!(counts["new.rs"], (5, 0));
        assert_eq!(counts.len(), 3);
    }
}
