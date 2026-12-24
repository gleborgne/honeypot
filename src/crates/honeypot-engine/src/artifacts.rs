//! Artifacts of an execution (spec §7, "Artefacts").
//!
//! Artifacts are named files stored in the execution's `artifacts/` folder, in the
//! data folder. Each orchestration scope has its own namespace: the root scope writes
//! directly in `artifacts/`, a sub-orchestration called by step `review` writes in
//! `artifacts/review/`. Only the input/output contract crosses scopes (copies).
//!
//! Virtual artifacts provided by the engine:
//! - `task.md` (statement of the task) and `execution.diff` (current diff, computed on
//!   demand) are shared by every scope;
//! - `human_feedback.md` (last human feedback of a `human_gate`) is per scope.

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::EngineError;

pub const TASK_MD: &str = "task.md";
pub const EXECUTION_DIFF: &str = "execution.diff";
pub const HUMAN_FEEDBACK_MD: &str = "human_feedback.md";
pub const SUMMARY_MD: &str = "summary.md";
/// Folder of the artifacts root holding the files attached to the task.
pub const TASK_ATTACHMENTS_DIR: &str = "attachments";
/// Line added to `task.md` when the task has attachments.
pub const TASK_ATTACHMENTS_NOTE: &str = "The files given with this task are in the `attachments/` folder next to this file; open those that matter.";
/// Artifact written by `submit_verdict`.
pub const VERDICT: &str = "verdict";

/// Artifacts shared by every scope, stored at the root of the artifacts folder.
fn is_shared(name: &str) -> bool {
    name == TASK_MD || name == EXECUTION_DIFF
}

/// Artifacts that only the engine writes.
pub fn is_reserved(name: &str) -> bool {
    is_shared(name)
}

/// One scope's view of the artifacts folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactScope {
    root: PathBuf,
    /// Relative folder of this scope, `""` for the root, `"review/"` for a child.
    rel: String,
}

impl ArtifactScope {
    pub fn root(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            rel: String::new(),
        }
    }

    /// Namespace of a sub-orchestration called by step `step`.
    pub fn child(&self, step: &str) -> Self {
        Self {
            root: self.root.clone(),
            rel: format!("{}{step}/", self.rel),
        }
    }

    pub fn root_dir(&self) -> &Path {
        &self.root
    }

    /// Accepts plain file names: letters, digits, `-`, `_`, `.`; no path, no `..`.
    pub fn validate_name(name: &str) -> Result<(), EngineError> {
        let ok = !name.is_empty()
            && name.len() <= 200
            && !name.starts_with('.')
            && !name.contains("..")
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if ok {
            Ok(())
        } else {
            Err(EngineError::InvalidArtifactName(name.to_owned()))
        }
    }

    /// File holding artifact `name` for this scope.
    pub fn path(&self, name: &str) -> PathBuf {
        if is_shared(name) {
            self.root.join(name)
        } else {
            // `rel` uses `/` (journal form); join it segment by segment so the
            // path keeps native separators.
            let mut path = self.root.clone();
            path.extend(self.rel.split('/').filter(|s| !s.is_empty()));
            path.join(name)
        }
    }

    /// Name recorded in the journal: relative to the artifacts folder (`review/findings`).
    pub fn journal_name(&self, name: &str) -> String {
        if is_shared(name) {
            name.to_owned()
        } else {
            format!("{}{name}", self.rel)
        }
    }

    pub fn exists(&self, name: &str) -> bool {
        self.path(name).is_file()
    }

    /// Writes an artifact atomically (temporary file + rename).
    pub fn write(&self, name: &str, content: &[u8]) -> Result<PathBuf, EngineError> {
        Self::validate_name(name)?;
        let path = self.path(name);
        let dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.root.clone());
        fs::create_dir_all(&dir).map_err(|e| EngineError::io(&dir, e))?;
        let tmp = dir.join(format!(".{name}.tmp"));
        fs::write(&tmp, content).map_err(|e| EngineError::io(&tmp, e))?;
        fs::rename(&tmp, &path).map_err(|e| EngineError::io(&path, e))?;
        Ok(path)
    }

    pub fn read_to_string(&self, name: &str) -> Result<String, EngineError> {
        let path = self.path(name);
        fs::read_to_string(&path).map_err(|e| EngineError::io(&path, e))
    }

    /// Copies artifact `from_name` of `from` into this scope as `to_name`.
    pub fn copy_from(
        &self,
        from: &ArtifactScope,
        from_name: &str,
        to_name: &str,
    ) -> Result<PathBuf, EngineError> {
        let src = from.path(from_name);
        let content = fs::read(&src).map_err(|e| EngineError::io(&src, e))?;
        self.write(to_name, &content)
    }
}

/// Writes `task.md` and, when the task has attachments (`src`, the task's `files/`), copies
/// them to `<artifacts root>/attachments/` so the relative links of the description
/// resolve. Snapshot semantics: what exists now; called again at each agent step launch
/// to pick up later uploads. Returns whether the task has attachments. Without any,
/// `task.md` is exactly [`crate::TaskSpec::to_markdown`].
pub fn sync_task_attachments(
    src: &Path,
    root: &ArtifactScope,
    task: &crate::TaskSpec,
) -> Result<bool, EngineError> {
    sync_files(src, root, task, "")
}

/// Captures staged for points must not become inputs of unrelated runs. A review
/// can supply its own selection after launch, including in a nested scope.
pub(crate) fn sync_files(
    src: &Path,
    root: &ArtifactScope,
    task: &crate::TaskSpec,
    feedback: &str,
) -> Result<bool, EngineError> {
    let files: Vec<PathBuf> = match fs::read_dir(src) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                        if n.starts_with("hp-point-") {
                            let link = format!("attachments/{n})");
                            task.description.contains(&link) || feedback.contains(&link)
                        } else {
                            !n.starts_with('.')
                        }
                    })
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    let has = !files.is_empty();
    let markdown = task.to_markdown_with(has);
    if root.read_to_string(TASK_MD).ok().as_deref() != Some(markdown.as_str()) {
        root.write(TASK_MD, markdown.as_bytes())?;
    }
    if has {
        let dest = root.root_dir().join(TASK_ATTACHMENTS_DIR);
        fs::create_dir_all(&dest).map_err(|e| EngineError::io(&dest, e))?;
        for file in files {
            let Some(name) = file.file_name() else {
                continue;
            };
            let target = dest.join(name);
            if !target.exists() {
                fs::copy(&file, &target).map_err(|e| EngineError::io(&target, e))?;
            }
        }
    }
    Ok(has)
}

/// Reads `field` (dotted path, e.g. `result.status`) of a JSON document.
pub fn json_field<'a>(value: &'a serde_json::Value, field: &str) -> Option<&'a serde_json::Value> {
    field
        .split('.')
        .try_fold(value, |current, segment| current.get(segment))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain_files() {
        for ok in ["plan.md", "review.findings.json", "ci_logs", "a-b_c"] {
            assert!(ArtifactScope::validate_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "../x", "a/b", "a\\b", ".hidden", "x..y", "c:x"] {
            assert!(ArtifactScope::validate_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn child_scopes_share_task_and_diff_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = ArtifactScope::root(dir.path());
        let child = root.child("review");
        assert_eq!(child.path(TASK_MD), root.path(TASK_MD));
        assert_ne!(child.path("plan.md"), root.path("plan.md"));
        assert_eq!(child.journal_name("findings"), "review/findings");
        child.write("findings", b"x").unwrap();
        assert!(child.exists("findings"));
        assert!(!root.exists("findings"));
    }

    #[test]
    fn json_field_follows_dotted_paths() {
        let v = serde_json::json!({"a": {"b": "ok"}});
        assert_eq!(json_field(&v, "a.b"), Some(&serde_json::json!("ok")));
        assert_eq!(json_field(&v, "a.c"), None);
    }
}
