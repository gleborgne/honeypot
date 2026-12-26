//! Snapshots compared with each other, kept under another name or forgotten one by one. Nothing
//! here reads or writes the files of the person.

use crate::{GitError, Repo, Result};

impl Repo {
    /// Unified diff between two revisions or trees, of `paths` only when there are some. A
    /// renamed file is one that leaves and one that comes.
    pub fn diff_between(&self, from: &str, to: &str, paths: &[String]) -> Result<String> {
        for rev in [from, to] {
            if rev.starts_with('-') {
                return Err(GitError::InvalidName(rev.to_owned()));
            }
        }
        let out = self
            .git()
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["diff", "--no-color", "--no-ext-diff", "--no-textconv"])
            .arg("--no-renames")
            // Whatever the settings of the human (`diff.noprefix`...).
            .args(["--src-prefix=a/", "--dst-prefix=b/"])
            .args([from, to])
            .arg("--")
            .args(paths)
            .run()?;
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Keeps the commit `rev` under the checkpoint `name` of an execution. Returns its ref.
    pub fn keep_revision(&self, execution: &str, rev: &str, name: &str) -> Result<String> {
        let target = Self::checkpoint_ref(execution, name)?;
        let commit = self
            .resolve(rev)?
            .ok_or_else(|| GitError::CheckpointNotFound(rev.to_owned()))?;
        self.git()
            .arg("update-ref")
            .arg(&target)
            .arg(&commit)
            .run()?;
        Ok(target)
    }

    /// Forgets the checkpoints of an execution whose name `drop` accepts. Returns how many.
    pub fn forget_checkpoints(
        &self,
        execution: &str,
        drop: impl Fn(&str) -> bool,
    ) -> Result<usize> {
        let known = self.list_checkpoints(execution)?;
        let script: Vec<String> = known
            .iter()
            .filter(|c| drop(&c.step))
            .map(|c| format!("delete {}\n", c.reference))
            .collect();
        if !script.is_empty() {
            self.git()
                .args(["update-ref", "--stdin"])
                .input(script.concat().into_bytes())
                .run()?;
        }
        Ok(script.len())
    }
}
