//! The online repository of a repository, and what this copy has that it does not: which
//! branches are there, which commits are only here, and how to bring one commit.
//!
//! Nothing here touches the working tree, a local branch or `HEAD`: a fetch only moves the
//! remote-tracking branches, as `git fetch` does.

use std::collections::HashMap;
use std::process::Output;
use std::time::Duration;

use crate::cmd::Git;
use crate::work_state::{OwnCommit, parse_commit};
use crate::{ActionError, GitError, Repo, Result};

/// The list of the online branches is one short answer.
const LIST_LIMIT: Duration = Duration::from_secs(15);
/// Bringing the commits of a repository left alone for months takes longer.
const FETCH_LIMIT: Duration = Duration::from_secs(5 * 60);
/// Local branches looked at, latest first: the current and the main ones always are.
const MAX_LOCAL: usize = 30;
/// Commits described per branch; the counts cover all of them.
const MAX_COMMITS: usize = 20;

/// What the online repository answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Online {
    Reached,
    /// What git said, in one line, without the password a URL may hold.
    Refused(String),
    /// The repository has no remote.
    NoRemote,
}

/// Where a branch is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tip {
    pub id: String,
    /// `None` when the commit was not brought here yet.
    pub commit: Option<OwnCommit>,
}

/// A branch, online or here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub online: Option<Tip>,
    /// There is a local branch of that name.
    pub here: bool,
    /// Told only when it is not where the online one is.
    pub local: Option<Tip>,
    /// The commits the online branch does not have, newest first, 20 at most. For a branch that
    /// is not online: those no online branch has.
    pub only_here: Vec<OwnCommit>,
    pub ahead: u32,
    /// The commits of the online branch the local one does not have.
    pub behind: u32,
}

/// A copy of a repository, next to its online one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCopy {
    pub online: Online,
    /// The branch and the commit checked out.
    pub branch: Option<String>,
    pub head: Option<OwnCommit>,
    /// The default branch.
    pub main: Option<String>,
    /// The main one, the current one, then the latest first.
    pub branches: Vec<Branch>,
    /// Files changed since the last commit.
    pub changed_files: u32,
}

/// What the online repository said of its branches: asked once, compared as often as needed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub online: Online,
    heads: Option<Heads>,
}

/// The branches of the online repository, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Heads {
    main: Option<String>,
    tips: HashMap<String, String>,
}

impl Repo {
    /// Compares this copy with what its online repository said, or with what was last seen of
    /// it when it refused. Reads this disk only.
    pub fn compare_online(&self, asked: Asked) -> Result<LocalCopy> {
        let bases = self.bases()?;
        let Asked { online, heads } = asked;
        let known = match &bases.remote {
            Some(remote) => self.tracked(remote)?,
            None => HashMap::new(),
        };
        let heads = heads.unwrap_or_else(|| Heads {
            main: None,
            tips: known
                .iter()
                .map(|(name, commit)| (name.clone(), commit.id.clone()))
                .collect(),
        });
        let branch = self.current_branch()?;
        let main = heads.main.clone().or(bases.main);
        let mut branches = self.local_branches(
            bases.remote.as_deref(),
            &heads,
            &known,
            [branch.as_deref(), main.as_deref()],
        )?;
        for (name, id) in &heads.tips {
            if !branches.iter().any(|b| b.name == *name) {
                branches.push(Branch {
                    name: name.clone(),
                    online: Some(tip(id, known.get(name))),
                    here: false,
                    local: None,
                    only_here: Vec::new(),
                    ahead: 0,
                    behind: 0,
                });
            }
        }
        branches.sort_by_key(|b| {
            let last = b.local.as_ref().or(b.online.as_ref());
            let at = last.and_then(|tip| tip.commit.as_ref()).map(|c| c.at);
            (
                Some(&b.name) != main.as_ref(),
                Some(&b.name) != branch.as_ref(),
                std::cmp::Reverse(at),
                b.name.clone(),
            )
        });
        let head = match self.head()? {
            Some(_) => self.log("HEAD", &[], 1)?.pop(),
            None => None,
        };
        Ok(LocalCopy {
            online,
            branch,
            head,
            main,
            branches,
            changed_files: self.changed_files()?,
        })
    }

    /// Asks the online repository for its branches, and brings their commits here when some are
    /// missing, for `fetch_limit` at most.
    pub fn ask_online(&self, fetch_limit: Duration) -> Result<Asked> {
        let refused = |why| Asked {
            online: Online::Refused(why),
            heads: None,
        };
        let Some(remote) = self.bases()?.remote else {
            return Ok(Asked {
                online: Online::NoRemote,
                heads: None,
            });
        };
        let remote = remote.as_str();
        let listed = self
            .without_questions()
            .args(["ls-remote", "--symref", remote, "HEAD", "refs/heads/*"])
            .output_within(LIST_LIMIT)?;
        let Some(out) = listed else {
            return Ok(refused(ActionError::TimedOut(LIST_LIMIT).to_string()));
        };
        if !out.status.success() {
            return Ok(refused(first_words(&out)));
        }
        let heads = Heads::parse(&String::from_utf8_lossy(&out.stdout));
        let known = self.tracked(remote)?;
        let is_new = |(name, id): (&String, &String)| known.get(name).map(|c| &c.id) != Some(id);
        if heads.tips.iter().any(is_new) {
            // Too long, or refused after all: the branches are known, their commits are not. The
            // launch brings the one it needs.
            let _ = self
                .without_questions()
                .args(["fetch", "--quiet", "--no-tags", remote])
                .output_within(fetch_limit)?;
        }
        Ok(Asked {
            online: Online::Reached,
            heads: Some(heads),
        })
    }

    /// Brings `commit` here, from the online `branch`, unless it is already there. `false`: the
    /// branch no longer has it.
    pub fn bring(&self, branch: &str, commit: &str) -> std::result::Result<bool, ActionError> {
        check_branch(branch)?;
        if !is_commit_id(commit) {
            return Err(GitError::InvalidName(commit.to_owned()).into());
        }
        if self.resolve(commit)?.is_some() {
            return Ok(true);
        }
        let remote = self.bases()?.remote.ok_or(ActionError::NoRemote)?;
        let out = self
            .without_questions()
            .args(["fetch", "--quiet", "--no-tags", &remote])
            .arg(format!(
                "+refs/heads/{branch}:refs/remotes/{remote}/{branch}"
            ))
            .output_within(FETCH_LIMIT)?
            .ok_or(ActionError::TimedOut(FETCH_LIMIT))?;
        if !out.status.success() {
            return Err(ActionError::FetchFailed(first_words(&out)));
        }
        Ok(self.resolve(commit)?.is_some())
    }

    /// Puts a local branch online under its own name, up to `commit` and no further, whatever is
    /// checked out. `false`: the branch no longer has that commit.
    pub fn push_named(&self, branch: &str, commit: &str) -> std::result::Result<bool, ActionError> {
        check_branch(branch)?;
        let here = format!("refs/heads/{branch}");
        if !is_commit_id(commit)
            || self.resolve(commit)?.is_none()
            || self.resolve(&here)?.is_none()
            || !self.is_ancestor(commit, &here)?
        {
            return Ok(false);
        }
        self.push_ref(branch, commit)?;
        Ok(true)
    }

    /// How many commits `branch` has online that `commit` does not. `None`: one of the two is
    /// not known here.
    pub fn missing_from(&self, commit: &str, tip: &str) -> Result<Option<u32>> {
        if !is_commit_id(commit) || !is_commit_id(tip) {
            return Ok(None);
        }
        if self.resolve(commit)?.is_none() || self.resolve(tip)?.is_none() {
            return Ok(None);
        }
        self.count(tip, commit).map(Some)
    }

    /// Whether an online branch other than `branch` itself holds all of it: it was merged there.
    pub fn is_held_online(&self, branch: &str) -> Result<bool> {
        let text = self
            .git()
            .args(["for-each-ref", "--format=%(refname:lstrip=3)"])
            .arg(format!("--contains=refs/heads/{branch}"))
            .arg("refs/remotes")
            .text()?;
        Ok(text.lines().any(|name| name != branch))
    }

    /// The addresses of the remote, `origin` or else the first one, as git rewrites it
    /// (`insteadOf`). It may hold a password: never show it.
    pub fn online_url(&self) -> Result<Option<String>> {
        let text = self.git().args(["remote", "-v"]).text()?;
        let urls: Vec<(&str, &str)> = text
            .lines()
            .filter_map(|line| line.strip_suffix(" (fetch)")?.split_once('\t'))
            .collect();
        let origin = urls.iter().find(|(name, _)| *name == "origin");
        Ok(origin.or(urls.first()).map(|(_, url)| (*url).to_owned()))
    }

    /// Nobody is there to answer a question.
    pub(crate) fn without_questions(&self) -> Git {
        self.git()
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env("GCM_INTERACTIVE", "never")
    }

    /// The last seen commit of each online branch.
    fn tracked(&self, remote: &str) -> Result<HashMap<String, OwnCommit>> {
        let prefix = format!("refs/remotes/{remote}/");
        let refs = self.refs(&prefix, None)?;
        Ok(refs
            .into_iter()
            .filter(|(name, _)| name != "HEAD")
            .collect())
    }

    /// The branches under `prefix`, with their commit, latest first.
    fn refs(&self, prefix: &str, most: Option<usize>) -> Result<Vec<(String, OwnCommit)>> {
        let mut command = self
            .git()
            .args(["for-each-ref", "--sort=-committerdate"])
            .arg(
                "--format=%(refname)%1f%(objectname)%1f%(objectname:short)%1f%(contents:subject)\
                 %1f%(authorname)%1f%(committerdate:unix)",
            );
        if let Some(most) = most {
            command = command.arg(format!("--count={most}"));
        }
        let text = command.arg(prefix).text()?;
        text.lines()
            .map(|line| {
                let bad = || GitError::Parse(line.to_owned());
                let (name, commit) = line.split_once('\u{1f}').ok_or_else(bad)?;
                let name = name.strip_prefix(prefix).ok_or_else(bad)?;
                Ok((name.to_owned(), parse_commit(commit)?))
            })
            .collect()
    }

    /// The local branches that say something the online ones do not, and those that are where
    /// the online ones are.
    fn local_branches(
        &self,
        remote: Option<&str>,
        heads: &Heads,
        known: &HashMap<String, OwnCommit>,
        always: [Option<&str>; 2],
    ) -> Result<Vec<Branch>> {
        let mut found = self.refs("refs/heads/", Some(MAX_LOCAL))?;
        for name in always.into_iter().flatten() {
            if !found.iter().any(|(known, _)| known == name) {
                let named = self.refs("refs/heads/", None)?;
                found.extend(named.into_iter().filter(|(known, _)| known == name));
            }
        }
        let mut out = Vec::new();
        for (name, commit) in found {
            let online = heads.tips.get(&name).map(|id| tip(id, known.get(&name)));
            let mut branch = Branch {
                only_here: Vec::new(),
                ahead: 0,
                behind: 0,
                here: true,
                local: None,
                online,
                name,
            };
            if branch.online.as_ref().is_some_and(|on| on.id == commit.id) {
                out.push(branch);
                continue;
            }
            let here = format!("refs/heads/{}", branch.name);
            match &branch.online {
                Some(Tip {
                    id,
                    commit: Some(_),
                }) => {
                    branch.ahead = self.count(&here, id)?;
                    branch.behind = self.count(id, &here)?;
                    branch.only_here = self.log(&here, &[id], MAX_COMMITS)?;
                }
                // Not brought here: nothing to compare with.
                Some(_) => {}
                None => {
                    if let Some(remote) = remote {
                        let others = format!("--remotes={remote}");
                        branch.only_here = self.log(&here, &[&others], MAX_COMMITS)?;
                        branch.ahead = self.count(&here, &others)?;
                    }
                }
            }
            branch.local = Some(Tip {
                id: commit.id.clone(),
                commit: Some(commit),
            });
            out.push(branch);
        }
        Ok(out)
    }

    /// The commits of `rev` that `without` (revisions, or an option of `git log`) do not have.
    fn log(&self, rev: &str, without: &[&str], most: usize) -> Result<Vec<OwnCommit>> {
        let mut command = self
            .git()
            .args(["log", "-z", "--no-show-signature"])
            .arg("--format=%H%x1f%h%x1f%s%x1f%an%x1f%ct")
            .arg(format!("--max-count={most}"))
            .arg(rev);
        if !without.is_empty() {
            command = command.arg("--not").args(without);
        }
        let raw = command.arg("--").run()?.stdout;
        String::from_utf8_lossy(&raw)
            .split('\0')
            .filter(|line| !line.is_empty())
            .map(parse_commit)
            .collect()
    }

    fn count(&self, rev: &str, without: &str) -> Result<u32> {
        let text = self
            .git()
            .args(["rev-list", "--count", rev, "--not", without, "--"])
            .text()?;
        text.parse()
            .map_err(|_| GitError::Parse(format!("rev-list --count: {text}")))
    }

    fn changed_files(&self) -> Result<u32> {
        let raw = self
            .git()
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args(["-c", "status.renames=false"])
            .args(["status", "--porcelain", "-z", "--untracked-files=all"])
            .run()?
            .stdout;
        let files = raw.split(|b| *b == 0).filter(|r| !r.is_empty()).count();
        Ok(u32::try_from(files).unwrap_or(u32::MAX))
    }
}

impl Heads {
    /// `git ls-remote --symref <remote> HEAD refs/heads/*`.
    fn parse(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.lines() {
            let Some((what, name)) = line.split_once('\t') else {
                continue;
            };
            if let Some(target) = what.strip_prefix("ref: ") {
                if name == "HEAD" {
                    out.main = target.strip_prefix("refs/heads/").map(str::to_owned);
                }
            } else if let Some(branch) = name.strip_prefix("refs/heads/") {
                out.tips.insert(branch.to_owned(), what.to_owned());
            }
        }
        // An empty repository, or a default branch nobody pushed.
        out.main = out.main.filter(|main| out.tips.contains_key(main));
        out
    }
}

fn tip(id: &str, known: Option<&OwnCommit>) -> Tip {
    Tip {
        id: id.to_owned(),
        commit: known.filter(|commit| commit.id == id).cloned(),
    }
}

fn is_commit_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A name git would take for a branch, and never for an option or another ref.
fn check_branch(name: &str) -> Result<()> {
    let bad = name.is_empty()
        || name.starts_with(['-', '/', '.'])
        || name.ends_with(['/', '.'])
        || name.ends_with(".lock")
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name.contains(|c: char| c.is_control() || " ~^:?*[\\".contains(c));
    if bad {
        return Err(GitError::InvalidName(name.to_owned()));
    }
    Ok(())
}

/// What git said first, in one line: `Permission denied (publickey)`.
fn first_words(out: &Output) -> String {
    let text = String::from_utf8_lossy(&out.stderr);
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.to_ascii_lowercase().starts_with("warning"))
        .unwrap_or_default();
    let line = ["fatal: ", "remote: ", "ERROR: "]
        .iter()
        .fold(line, |line, prefix| {
            line.strip_prefix(prefix).unwrap_or(line)
        });
    without_secrets(line.trim_end_matches('.'))
}

/// `https://me:token@host/…` gives `https://host/…`.
pub(crate) fn without_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let end = after
            .find(|c: char| c == '/' || c == '\'' || c == '"' || c.is_whitespace())
            .unwrap_or(after.len());
        let (authority, tail) = after.split_at(end);
        out.push_str(authority.rsplit('@').next().unwrap_or(authority));
        rest = tail;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_of_git_never_holds_the_password_of_a_url() {
        assert_eq!(
            without_secrets("unable to access 'https://me:tok@en@host.example/a/b.git/': 403"),
            "unable to access 'https://host.example/a/b.git/': 403"
        );
        assert_eq!(without_secrets("Permission denied"), "Permission denied");
    }

    #[test]
    fn a_name_that_is_not_a_branch_is_refused() {
        for name in ["", "-x", "a..b", "a b", "a:b", "+a", "refs*", "a.lock"] {
            let refused = check_branch(name).is_err();
            assert_eq!(refused, name != "+a", "{name:?}");
        }
        assert!(check_branch("feature/été-2").is_ok());
        assert!(!is_commit_id("HEAD"));
        assert!(is_commit_id(&"a1".repeat(20)));
    }

    #[test]
    fn the_default_branch_must_be_online() {
        let heads = Heads::parse("ref: refs/heads/main\tHEAD\nabc\tHEAD\nabc\trefs/heads/main\n");
        assert_eq!(heads.main.as_deref(), Some("main"));
        assert_eq!(heads.tips.len(), 1);
        assert_eq!(Heads::parse("ref: refs/heads/main\tHEAD\n").main, None);
    }
}
