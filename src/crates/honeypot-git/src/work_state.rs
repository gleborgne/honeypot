//! What git says about a working tree: what is not committed, the commits the main branch does
//! not have, and which of them a remote has. Read-only, a handful of commands.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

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

/// The remote and the main branch of a repository.
#[derive(Debug, Default)]
pub(crate) struct Bases {
    /// `origin`, else the first one.
    pub remote: Option<String>,
    pub main: Option<String>,
    /// The local main branch and the one of the remote, those that exist (full ref names).
    pub main_refs: Vec<String>,
}

impl Bases {
    pub fn is_main(&self, branch: Option<&str>) -> bool {
        branch.is_some() && branch == self.main.as_deref()
    }
}

impl Repo {
    pub(crate) fn bases(&self) -> Result<Bases> {
        let remotes = self.git().arg("remote").text()?;
        let remote = remotes
            .lines()
            .find(|r| *r == "origin")
            .or_else(|| remotes.lines().next())
            .map(str::to_owned);
        let mut args = vec![
            "for-each-ref".to_owned(),
            "--format=%(refname)%09%(symref)".to_owned(),
            "refs/heads".to_owned(),
        ];
        let prefix = remote.as_ref().map(|r| format!("refs/remotes/{r}/"));
        if let Some(prefix) = &prefix {
            args.extend(["HEAD", "main", "master"].map(|n| format!("{prefix}{n}")));
        }
        let text = self.git().args(&args).text()?;
        let refs: HashMap<&str, &str> = text
            .lines()
            .map(|l| l.split_once('\t').unwrap_or((l, "")))
            .collect();

        let remote_ref = |name: &str| prefix.as_ref().map(|p| format!("{p}{name}"));
        let default = remote_ref("HEAD")
            .and_then(|head| refs.get(head.as_str()).copied())
            .and_then(|target| target.strip_prefix(prefix.as_deref()?));
        let exists = |name: &&str| {
            refs.contains_key(format!("refs/heads/{name}").as_str())
                || remote_ref(name).is_some_and(|r| refs.contains_key(r.as_str()))
        };
        let main = default
            .or_else(|| ["main", "master"].into_iter().find(exists))
            .map(str::to_owned);
        let mut main_refs = Vec::new();
        if let Some(main) = &main {
            let local = format!("refs/heads/{main}");
            if refs.contains_key(local.as_str()) {
                main_refs.push(local);
            }
            if let Some(distant) = remote_ref(main)
                && (default.is_some() || refs.contains_key(distant.as_str()))
            {
                main_refs.push(distant);
            }
        }
        Ok(Bases {
            remote,
            main,
            main_refs,
        })
    }

    /// What git says about this working tree. Read-only.
    pub fn work_state(&self) -> Result<WorkState> {
        let bases = self.bases()?;
        let raw = self
            .git()
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args(["-c", "status.renames=true"])
            .args(["status", "--porcelain=v2", "--branch", "-z"])
            .arg("--untracked-files=all")
            .run()?
            .stdout;
        let status = Status::parse(&String::from_utf8_lossy(&raw))?;
        let mut state = WorkState {
            has_remote: bases.remote.is_some(),
            branch: status.branch,
            files: status.files,
            ..WorkState::default()
        };
        self.count_lines(&mut state.files, status.born)?;
        if status.born {
            self.read_commits(&bases, &mut state)?;
        }
        state.main = bases.main;
        Ok(state)
    }

    fn count_lines(&self, files: &mut [ChangedPath], born: bool) -> Result<()> {
        if files.is_empty() {
            return Ok(());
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
        for file in files {
            if let Some((added, removed)) = counts.get(&file.path) {
                (file.added, file.removed) = (*added, *removed);
            } else if file.change == Change::Added && budget > 0 {
                budget -= 1;
                file.added = lines_of(&self.root.join(&file.path));
            }
        }
        Ok(())
    }

    fn read_commits(&self, bases: &Bases, state: &mut WorkState) -> Result<()> {
        let on_main = bases.is_main(state.branch.as_deref());
        if on_main && bases.remote.is_none() {
            return Ok(());
        }
        let mut log = self
            .git()
            .args(["log", "-z", "--no-show-signature"])
            .arg("--format=%H%x1f%h%x1f%s%x1f%an%x1f%ct")
            .args(["HEAD", "--not"]);
        log = if on_main {
            log.arg("--remotes")
        } else {
            log.args(&bases.main_refs)
        };
        let raw = log.arg("--").run()?.stdout;
        let text = String::from_utf8_lossy(&raw);
        let own: Vec<&str> = text.split('\0').filter(|l| !l.is_empty()).collect();
        let own_count = count(own.len());

        let mut only_here = HashSet::new();
        if !own.is_empty() && !on_main {
            let ids = self
                .git()
                .args(["rev-list", "HEAD", "--not", "--remotes"])
                .args(&bases.main_refs)
                .arg("--")
                .text()?;
            only_here = ids.lines().map(str::to_owned).collect();
        }
        state.unpushed = if on_main {
            own_count
        } else {
            count(only_here.len())
        };
        state.pushed = own_count.saturating_sub(state.unpushed);
        state.to_merge = if on_main { 0 } else { own_count };
        state.commits = own
            .iter()
            .take(MAX_COMMITS)
            .map(|line| {
                let mut commit = parse_commit(line)?;
                commit.pushed = !on_main && !only_here.contains(&commit.id);
                Ok(commit)
            })
            .collect::<Result<_>>()?;
        if !on_main && !bases.main_refs.is_empty() {
            let text = self
                .git()
                .args(["rev-list", "--count"])
                .args(&bases.main_refs)
                .args(["--not", "HEAD", "--"])
                .text()?;
            state.behind_main = text
                .parse()
                .map_err(|_| GitError::Parse(format!("rev-list --count: {text}")))?;
        }
        Ok(())
    }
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
    /// HEAD has a commit.
    born: bool,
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
                        out.born = id != "(initial)";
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
        assert!(!status.born);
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
