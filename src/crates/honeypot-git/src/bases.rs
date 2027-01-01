//! Where a repository sends its work: its remotes, its branches, and the main one.

use std::collections::hash_map::{DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};

use crate::{Repo, Result};

/// What the configuration says of the remotes, in one reading.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Remotes {
    /// Sorted, as `git remote` gives them.
    names: Vec<String>,
    /// The address of each one; absent when only git can tell it.
    urls: HashMap<String, String>,
    /// The remote each branch says it goes to, known or not.
    of_branch: HashMap<String, String>,
}

impl Remotes {
    /// `git config -z --get-regexp`: a key, a line break, its value.
    fn parse(text: &str) -> Self {
        let mut out = Self::default();
        let mut urls: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut rewritten = false;
        for record in text.split('\0').filter(|r| !r.is_empty()) {
            // A key alone has no value.
            let (key, value) = record.split_once('\n').unwrap_or((record, ""));
            let Some((section, rest)) = key.split_once('.') else {
                continue;
            };
            // `remote.pushDefault` names no remote.
            let Some((name, key)) = rest.rsplit_once('.') else {
                continue;
            };
            match (section, key) {
                ("branch", "remote") => {
                    out.of_branch.insert(name.to_owned(), value.to_owned());
                }
                ("url", "insteadof") => rewritten = true,
                // Git refuses such a name.
                ("remote", _) if name.starts_with('/') => {}
                ("remote", _) => {
                    let known = urls.entry(name).or_default();
                    if key == "url" {
                        known.push(value.trim());
                    }
                }
                _ => {}
            }
        }
        for (name, urls) in urls {
            out.names.push(name.to_owned());
            // An empty address takes back the ones before it, in a recent git only.
            if !rewritten && !urls.contains(&"") && !urls.is_empty() {
                out.urls.insert(name.to_owned(), urls[0].to_owned());
            }
        }
        out.names.sort();
        out
    }

    /// `origin`, else the first one.
    fn first(&self) -> Option<&str> {
        let origin = self.names.iter().find(|name| *name == "origin");
        origin.or(self.names.first()).map(String::as_str)
    }

    /// The remote a branch goes to: its own, else `origin`, else the first one.
    pub fn of(&self, branch: &str) -> Option<&str> {
        let own = self.of_branch.get(branch);
        own.filter(|own| self.names.contains(own))
            .map(String::as_str)
            .or_else(|| self.first())
    }

    /// Its address, when the configuration says it as it is.
    pub fn url(&self, remote: &str) -> Option<&str> {
        self.urls.get(remote).map(String::as_str)
    }
}

/// The branches, those of the remotes too: the commit of each one.
#[derive(Debug, Clone, Default)]
pub(crate) struct Refs {
    commits: HashMap<String, String>,
    /// The branch a name stands for (`refs/remotes/origin/HEAD`).
    targets: HashMap<String, String>,
    /// A remote has branches here.
    pub any_online: bool,
    /// Another one as soon as a branch comes, goes or moves.
    pub stamp: u64,
}

impl Refs {
    fn parse(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.lines() {
            let mut parts = line.split('\t');
            let (Some(name), Some(commit)) = (parts.next(), parts.next()) else {
                continue;
            };
            out.any_online |= name.starts_with("refs/remotes/");
            out.commits.insert(name.to_owned(), commit.to_owned());
            if let Some(target) = parts.next().filter(|target| !target.is_empty()) {
                out.targets.insert(name.to_owned(), target.to_owned());
            }
        }
        let mut hash = DefaultHasher::new();
        text.hash(&mut hash);
        out.stamp = hash.finish();
        out
    }

    /// The commit of a branch, by its full name.
    pub fn commit(&self, name: &str) -> Option<&str> {
        self.commits.get(name).map(String::as_str)
    }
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
    pub fn of(remotes: &Remotes, refs: &Refs) -> Self {
        let remote = remotes.first().map(str::to_owned);
        let prefix = remote.as_ref().map(|r| format!("refs/remotes/{r}/"));
        let remote_ref = |name: &str| prefix.as_ref().map(|p| format!("{p}{name}"));
        let default = remote_ref("HEAD")
            .and_then(|head| refs.targets.get(&head))
            .and_then(|target| target.strip_prefix(prefix.as_deref()?));
        let exists = |name: &&str| {
            refs.commit(&format!("refs/heads/{name}")).is_some()
                || remote_ref(name).is_some_and(|r| refs.commit(&r).is_some())
        };
        let main = default
            .or_else(|| ["main", "master"].into_iter().find(exists))
            .map(str::to_owned);
        let mut main_refs = Vec::new();
        if let Some(main) = &main {
            main_refs.push(format!("refs/heads/{main}"));
            main_refs.extend(remote_ref(main));
            main_refs.retain(|name| refs.commit(name).is_some());
        }
        Self {
            remote,
            main,
            main_refs,
        }
    }

    pub fn is_main(&self, branch: Option<&str>) -> bool {
        branch.is_some() && branch == self.main.as_deref()
    }
}

impl Repo {
    pub(crate) fn remotes(&self) -> Result<Remotes> {
        let git = self.git().args(["config", "-z", "--get-regexp"]);
        let git = git.arg(r"^(remote\..*|branch\..*\.remote|url\..*\.insteadof)$");
        let out = git.accept(1)?;
        Ok(Remotes::parse(&String::from_utf8_lossy(&out.stdout)))
    }

    pub(crate) fn branch_tips(&self) -> Result<Refs> {
        let format = "--format=%(refname)%09%(objectname)%09%(symref)";
        let git = self.git().args(["for-each-ref", format]);
        let text = git.args(["refs/heads", "refs/remotes"]).text()?;
        Ok(Refs::parse(&text))
    }

    pub(crate) fn bases(&self) -> Result<Bases> {
        Ok(Bases::of(&self.remotes()?, &self.branch_tips()?))
    }

    /// The address of a remote, rewritten as git does (`insteadOf`).
    pub(crate) fn url_of(&self, remotes: &Remotes, remote: &str) -> Result<String> {
        match remotes.url(remote) {
            Some(url) => Ok(url.to_owned()),
            None => self.git().args(["remote", "get-url"]).arg(remote).text(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes_of_a_configuration() {
        let text = "remote.zed.url\n/z\0remote.zed.url\n/z2\0remote.Alpha.fetch\n+x\0\
            remote.pushdefault\nzed\0remote.a.b.url\n/dots\0branch.topic/x.remote\nzed\0\
            branch.lost.remote\nghost\0remote./bad.url\n/x\0remote.flag.prune\0";
        let remotes = Remotes::parse(text);
        assert_eq!(remotes.names, ["Alpha", "a.b", "flag", "zed"]);
        assert_eq!(remotes.first(), Some("Alpha"));
        assert_eq!(remotes.of("topic/x"), Some("zed"));
        assert_eq!(remotes.of("lost"), Some("Alpha"));
        assert_eq!(remotes.url("zed"), Some("/z"));
        assert_eq!(remotes.url("a.b"), Some("/dots"));
        assert_eq!(remotes.url("Alpha"), None);

        let rewritten = format!("{text}url.https://x/.insteadof\nx:\0");
        assert_eq!(Remotes::parse(&rewritten).url("zed"), None);
        assert_eq!(Remotes::parse(""), Remotes::default());
    }
}
