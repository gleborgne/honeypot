//! Two versions of a file that Git cannot unite: reading them, writing them in one file with
//! marks, and merging once somebody chose.

use std::collections::BTreeMap;
use std::path::Path;

use crate::{GitError, Merge, Repo, Result};

/// The file to keep where a merge stops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keep {
    /// The one of the current branch.
    Ours,
    /// The one that comes in.
    Theirs,
    /// Another one, stored with [`Repo::store_blob`].
    Blob(String),
}

/// The start of the lines Git writes around two versions. The line of `=` between them is not
/// one of them: it is also how a title is underlined.
const MARKS: [&str; 2] = ["<<<<<<< ", ">>>>>>> "];

/// Two versions still stand one after the other in this text.
pub fn has_marks(text: &str) -> bool {
    text.lines()
        .any(|line| MARKS.iter().any(|mark| line.starts_with(mark)))
}

impl Repo {
    /// Like [`Repo::merge`], with the file to keep for each path where the merge stops. All or
    /// nothing: a path that stops it and is not in `keep` gives a [`Merge::Conflict`] with every
    /// such path, and the working tree is as before.
    pub fn merge_keeping(&self, rev: &str, keep: &BTreeMap<String, Keep>) -> Result<Merge> {
        if self.is_ancestor(rev, "HEAD")? {
            return Ok(Merge::UpToDate);
        }
        let out = self
            .git()
            .args(["merge", "--no-edit", "--quiet"])
            .arg(rev)
            .output()?;
        if out.status.success() {
            return self.merged();
        }
        let files = self.stopped_at();
        let ended = match &files {
            Ok(files) if !files.is_empty() && files.iter().all(|f| keep.contains_key(f)) => {
                Some(self.settle(files, keep))
            }
            _ => None,
        };
        if let Some(Ok(())) = ended {
            return self.merged();
        }
        // Fails when the merge never began, and there is nothing to undo then.
        let aborted = self.git().args(["merge", "--abort"]).run();
        if let Some(Err(e)) = ended {
            return Err(e);
        }
        let files = files?;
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

    fn merged(&self) -> Result<Merge> {
        let commit = self.head()?.unwrap_or_default();
        Ok(Merge::Merged { commit })
    }

    /// The files a merge that is not over stopped at.
    fn stopped_at(&self) -> Result<Vec<String>> {
        let raw = self
            .git()
            .args(["diff", "--name-only", "--diff-filter=U", "-z"])
            .run()?
            .stdout;
        Ok(raw
            .split(|b| *b == 0)
            .filter(|f| !f.is_empty())
            .map(|f| String::from_utf8_lossy(f).into_owned())
            .collect())
    }

    fn settle(&self, files: &[String], keep: &BTreeMap<String, Keep>) -> Result<()> {
        for file in files {
            let sides = self.sides(file)?;
            let side = |stage: u8| sides.iter().find(|s| s.stage == stage);
            let kept = match &keep[file] {
                Keep::Ours => side(2).map(|s| (s.mode.clone(), s.blob.clone())),
                Keep::Theirs => side(3).map(|s| (s.mode.clone(), s.blob.clone())),
                Keep::Blob(blob) => {
                    let mode = side(2).or(side(3)).map(|s| s.mode.clone());
                    Some((mode.unwrap_or_else(|| "100644".into()), blob.clone()))
                }
            };
            match kept {
                Some((mode, blob)) => {
                    self.git()
                        .args(["update-index", "--add", "--replace", "--cacheinfo"])
                        .arg(format!("{mode},{blob},{file}"))
                        .run()?;
                    self.git()
                        .args(["checkout-index", "--force", "--"])
                        .arg(file)
                        .run()?;
                }
                // The side they keep has no such file.
                None => {
                    self.git()
                        .args(["rm", "--quiet", "--force", "--"])
                        .arg(format!(":(literal){file}"))
                        .run()?;
                }
            }
        }
        self.git().args(["commit", "--no-edit", "--quiet"]).run()?;
        Ok(())
    }

    /// What the index holds of a file the merge stopped at.
    fn sides(&self, file: &str) -> Result<Vec<Side>> {
        let raw = self
            .git()
            .args(["ls-files", "--unmerged", "-z", "--"])
            .arg(format!(":(literal){file}"))
            .run()?
            .stdout;
        let text = String::from_utf8_lossy(&raw);
        let side = |line: &str| {
            let (what, _) = line.split_once('\t')?;
            let mut words = what.split(' ');
            Some(Side {
                mode: words.next()?.to_owned(),
                blob: words.next()?.to_owned(),
                stage: words.next()?.parse().ok()?,
            })
        };
        Ok(text.split('\0').filter_map(side).collect())
    }

    /// The bytes of `path` in the commit `rev`; `None` when it has no such file.
    pub fn file_in(&self, rev: &str, path: &str) -> Result<Option<Vec<u8>>> {
        let Some(commit) = self.resolve(rev)? else {
            return Ok(None);
        };
        let out = self
            .git()
            .args(["cat-file", "blob"])
            .arg(format!("{commit}:{path}"))
            .output()?;
        Ok(out.status.success().then_some(out.stdout))
    }

    /// Stores a text as the version of `path`, with the line ends this repository wants.
    pub fn store_blob(&self, path: &str, bytes: Vec<u8>) -> Result<String> {
        self.git()
            .args(["hash-object", "-w", "--stdin"])
            .arg(format!("--path={path}"))
            .input(bytes)
            .text()
    }

    /// Drops a merge that waits for somebody to unite its files. False: there is none. What was
    /// already united by hand goes; both versions stay in their commits.
    pub fn abort_merge(&self) -> Result<bool> {
        if self.resolve("MERGE_HEAD")?.is_none() {
            return Ok(false);
        }
        self.git().args(["merge", "--abort"]).run()?;
        Ok(true)
    }

    /// Commits everything the working tree holds, ignored files excepted. False: nothing to
    /// commit.
    pub fn commit_everything(&self, message: &str) -> Result<bool> {
        if !self.has_uncommitted_changes()? {
            return Ok(false);
        }
        self.git().args(["add", "--all"]).run()?;
        self.git()
            .args(["commit", "--quiet", "-m", message])
            .run()?;
        Ok(true)
    }

    /// The last commit `a` and `b` both come from.
    pub fn common_commit(&self, a: &str, b: &str) -> Result<Option<String>> {
        for rev in [a, b] {
            if rev.starts_with('-') {
                return Err(GitError::InvalidName(rev.to_string()));
            }
        }
        let out = self.git().arg("merge-base").arg(a).arg(b).output()?;
        let commit = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok((out.status.success() && !commit.is_empty()).then_some(commit))
    }

    /// The two versions in one text: what they agree on once, and both where they differ,
    /// between marks that carry their `names`. `dir`: an existing folder for the time of the
    /// work.
    pub fn both_versions(
        &self,
        dir: &Path,
        base: &[u8],
        (left, right): (&[u8], &[u8]),
        names: (&str, &str),
    ) -> Result<Vec<u8>> {
        let files = [("left", left), ("base", base), ("right", right)];
        let paths = files.map(|(name, _)| dir.join(format!("version-{name}.tmp")));
        for ((_, bytes), path) in files.iter().zip(&paths) {
            std::fs::write(path, bytes)?;
        }
        let out = self
            .git()
            .args(["merge-file", "-p", "-L", names.0, "-L", "", "-L", names.1])
            .args(&paths)
            .output();
        for path in &paths {
            let _ = std::fs::remove_file(path);
        }
        let out = out?;
        // The code is the number of places where they differ; above 127, it failed.
        match out.status.code() {
            Some(0..=127) => Ok(out.stdout),
            code => Err(GitError::CommandFailed {
                args: "merge-file".into(),
                code,
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            }),
        }
    }

    /// The lines of `text` its `base` does not have, first and last of each group, from 1.
    pub fn lines_added(&self, base: &[u8], text: &[u8]) -> Result<Vec<(u32, u32)>> {
        let dir = tempfile::tempdir()?;
        let paths = ["base", "text"].map(|name| dir.path().join(name));
        std::fs::write(&paths[0], base)?;
        std::fs::write(&paths[1], text)?;
        let out = self
            .git()
            .args([
                "diff",
                "--no-index",
                "--no-color",
                "--no-ext-diff",
                "--text",
            ])
            .args(["--ignore-cr-at-eol", "--unified=0", "--"])
            .args(&paths)
            .output()?;
        // The code says whether they differ.
        if !matches!(out.status.code(), Some(0 | 1)) {
            return Err(GitError::CommandFailed {
                args: "diff --no-index".into(),
                code: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            });
        }
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(text.lines().filter_map(added).collect())
    }
}

/// `@@ -3 +4,2 @@`: the lines 4 and 5. A place where lines only went away adds nothing.
fn added(line: &str) -> Option<(u32, u32)> {
    let place = line.strip_prefix("@@ -")?.split_once(" +")?.1;
    let place = place.split_once(" @@")?.0;
    let (first, count) = place.split_once(',').unwrap_or((place, "1"));
    let (first, count): (u32, u32) = (first.parse().ok()?, count.parse().ok()?);
    (count > 0).then(|| (first, first + count - 1))
}

struct Side {
    mode: String,
    blob: String,
    /// 1: where both come from; 2: ours; 3: theirs.
    stage: u8,
}
