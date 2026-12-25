//! The files of a working tree as git knows them: which are ignored, a search over their paths,
//! and what changed in one of them.

use std::collections::HashSet;

use crate::{GitError, Repo, Result};

impl Repo {
    /// Those of `paths` (relative to the root, with `/`) that git ignores.
    pub fn ignored(&self, paths: &[String]) -> Result<HashSet<String>> {
        if paths.is_empty() {
            return Ok(HashSet::new());
        }
        let input: Vec<u8> = paths
            .iter()
            .flat_map(|p| p.bytes().chain(std::iter::once(0)))
            .collect();
        let out = self
            .git()
            .args(["check-ignore", "-z", "--stdin"])
            .input(input)
            .output()?;
        match out.status.code() {
            // 1: none of them is.
            Some(0 | 1) => Ok(names(&out.stdout).collect()),
            code => Err(GitError::CommandFailed {
                args: "check-ignore".to_owned(),
                code,
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
            }),
        }
    }

    /// Those of `paths` (relative to the root, with `/`) that the last commit holds.
    pub fn committed(&self, paths: &[String]) -> Result<HashSet<String>> {
        if paths.is_empty() || self.head()?.is_none() {
            return Ok(HashSet::new());
        }
        let out = self
            .git()
            .args(["ls-tree", "-r", "-z", "--name-only", "--full-tree", "HEAD"])
            .arg("--")
            .args(paths)
            .run()?;
        Ok(names(&out.stdout).collect())
    }

    /// The files whose path contains `text`, whatever the case, `limit` at most. Ignored files
    /// do not count.
    pub fn find_files(&self, text: &str, limit: usize) -> Result<Vec<String>> {
        let raw = self
            .git()
            .args(["ls-files", "-z", "--cached", "--others"])
            .args(["--exclude-standard", "--deduplicate"])
            .run()?
            .stdout;
        let wanted = text.to_lowercase();
        let mut found: Vec<String> = names(&raw)
            // A nested repository ends with `/`.
            .filter(|p| !p.ends_with('/') && p.to_lowercase().contains(&wanted))
            .collect();
        found.sort();
        found.dedup();
        // Deleted, not committed yet: still in the index.
        found.retain({
            let mut left = limit;
            move |p| {
                let kept = left > 0 && self.root.join(p).is_file();
                left -= usize::from(kept);
                kept
            }
        });
        Ok(found)
    }

    /// Unified diff of one file: its content now, committed or not, against the commit where
    /// the branch left the main one. On the main branch: against the last commit.
    pub fn file_diff(&self, path: &str) -> Result<String> {
        let base = match self.head()? {
            Some(head) => self.start_of_branch()?.unwrap_or(head),
            // No commit yet: against nothing.
            None => self
                .git()
                .args(["hash-object", "-t", "tree", "--stdin"])
                .text()?,
        };
        let index = self.copied_index()?;
        // Fails for an ignored path or one that never existed: nothing changed there.
        let _ = self
            .git()
            .env("GIT_INDEX_FILE", &index.path)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["add", "-A", "--"])
            .arg(path)
            .output()?;
        let out = self
            .git()
            .env("GIT_INDEX_FILE", &index.path)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["diff", "--cached", "--no-color", "--no-ext-diff"])
            .args(["--no-textconv", "--no-renames"])
            // Whatever the settings of the human (`diff.noprefix`...).
            .args(["--src-prefix=a/", "--dst-prefix=b/"])
            .arg(base)
            .arg("--")
            .arg(path)
            .run()?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// The commit where the current branch left the main one; `None` on the main branch, or
    /// when there is nothing to compare with.
    fn start_of_branch(&self) -> Result<Option<String>> {
        let bases = self.bases()?;
        if bases.main_refs.is_empty() || bases.is_main(self.current_branch()?.as_deref()) {
            return Ok(None);
        }
        let out = self
            .git()
            .args(["merge-base", "HEAD"])
            .args(&bases.main_refs)
            .output()?;
        let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        Ok((out.status.success() && !id.is_empty()).then_some(id))
    }
}

/// The names of a `-z` output.
fn names(raw: &[u8]) -> impl Iterator<Item = String> + '_ {
    raw.split(|b| *b == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf8_lossy(name).into_owned())
}
