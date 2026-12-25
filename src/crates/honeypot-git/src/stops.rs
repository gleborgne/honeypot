//! The files a merge between two commits stops at, without touching any folder.

use std::collections::BTreeMap;

use crate::{GitError, Repo, Result};

/// The texts Git compares for one path where a merge stops, by their ids. When a side moved the
/// file, the other one has its text under the old name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stages {
    /// Where both come from.
    pub base: Option<String>,
    /// `None`: this side has no such file.
    pub ours: Option<String>,
    pub theirs: Option<String>,
}

impl Repo {
    /// What merging the commit `theirs` into the commit `ours` stops at, by path.
    pub fn merge_stops(&self, ours: &str, theirs: &str) -> Result<BTreeMap<String, Stages>> {
        for rev in [ours, theirs] {
            if rev.starts_with('-') {
                return Err(GitError::InvalidName(rev.to_string()));
            }
        }
        let out = self
            .git()
            .args(["merge-tree", "--write-tree", "-z", "--no-messages"])
            .args([ours, theirs])
            .output()?;
        // 1: it stops. An unknown commit is 1 too, without a tree.
        if !matches!(out.status.code(), Some(0 | 1)) || out.stdout.is_empty() {
            return Err(GitError::CommandFailed {
                args: "merge-tree".into(),
                code: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            });
        }
        let mut stops: BTreeMap<String, Stages> = BTreeMap::new();
        // The tree first, then `<mode> <id> <stage>\t<path>`.
        for line in String::from_utf8_lossy(&out.stdout).split('\0').skip(1) {
            let Some((what, path)) = line.split_once('\t') else {
                continue;
            };
            let mut words = what.split(' ').skip(1);
            let (Some(id), Some(stage)) = (words.next(), words.next()) else {
                continue;
            };
            let stages = stops.entry(path.to_owned()).or_default();
            let side = match stage {
                "1" => &mut stages.base,
                "2" => &mut stages.ours,
                _ => &mut stages.theirs,
            };
            *side = Some(id.to_owned());
        }
        Ok(stops)
    }

    /// The id of the text of `path` in the commit `rev`; `None` when it has no such file.
    pub fn blob_in(&self, rev: &str, path: &str) -> Result<Option<String>> {
        let Some(commit) = self.resolve(rev)? else {
            return Ok(None);
        };
        let out = self
            .git()
            .args(["rev-parse", "--verify", "--quiet"])
            .arg(format!("{commit}:{path}"))
            .output()?;
        let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok(out.status.success().then_some(id))
    }

    /// The bytes of a text by its id.
    pub fn read_blob(&self, id: &str) -> Result<Vec<u8>> {
        Ok(self.git().args(["cat-file", "blob", id]).run()?.stdout)
    }
}
