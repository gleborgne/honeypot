//! Checkpoints of the code, and artifacts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use honeypot_core::{ExecutionEvent, StepId};

use crate::artifacts::EXECUTION_DIFF;
use crate::error::EngineError;
use crate::sync::lock;
use crate::workspace::WorkspaceMode;

use super::{ExecutionCtx, Scope};

impl ExecutionCtx {
    // -----------------------------------------------------------------------
    // Checkpoints and artifacts
    // -----------------------------------------------------------------------

    pub fn checkpoint(&self, step: &StepId) -> Result<(), EngineError> {
        for r in self.workspace.checkpoint(self.id.as_str(), step.as_str())? {
            self.append(ExecutionEvent::Checkpoint {
                step: step.clone(),
                repo: r.repo,
                git_ref: r.git_ref,
            })?;
        }
        Ok(())
    }

    /// Puts the code back to the checkpoint taken before `step` (where one exists).
    pub fn restore(&self, step: &StepId) -> Result<(), EngineError> {
        for (r, safety) in self.workspace.restore(self.id.as_str(), step.as_str())? {
            self.append(ExecutionEvent::CheckpointRestored {
                step: step.clone(),
                repo: r.repo,
                git_ref: r.git_ref,
                safety_ref: Some(safety),
            })?;
        }
        Ok(())
    }

    /// A rollback would also erase the work of other executions running on the
    /// same current branch (§8): it is refused then.
    pub fn rollback_blocked(&self) -> bool {
        if self.workspace.mode() != WorkspaceMode::CurrentBranch {
            return false;
        }
        let mine: BTreeSet<PathBuf> = self
            .workspace
            .repos()
            .iter()
            .map(|r| r.source.clone())
            .collect();
        let others: Vec<Arc<ExecutionCtx>> = lock(&self.services.executions)
            .values()
            .filter(|c| c.id != self.id)
            .cloned()
            .collect();
        others.iter().any(|other| {
            other.workspace.mode() == WorkspaceMode::CurrentBranch
                && other
                    .workspace
                    .repos()
                    .iter()
                    .any(|r| mine.contains(&r.source))
        })
    }

    /// Computes `execution.diff`: current code against the first checkpoint of the execution.
    pub fn execution_diff(&self) -> Result<String, EngineError> {
        let bases: BTreeMap<String, String> = self.journal.with_state(|state| {
            let mut bases = BTreeMap::new();
            for c in &state.checkpoints {
                bases
                    .entry(c.repo.clone())
                    .or_insert_with(|| c.git_ref.clone());
            }
            bases
        });
        Ok(self.workspace.diff(&bases)?)
    }

    /// Writes the virtual artifacts among `names` that are computed on demand.
    pub fn materialize<'a>(
        &self,
        scope: &Scope,
        names: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), EngineError> {
        // Images uploaded to the task since the launch are copied next to `task.md`.
        let feedback = scope
            .artifacts
            .read_to_string(crate::artifacts::HUMAN_FEEDBACK_MD)
            .unwrap_or_default();
        crate::artifacts::sync_files(
            &self.folder.files(),
            &self.root_scope.artifacts,
            &self.task,
            &feedback,
        )?;
        for name in names {
            if name == EXECUTION_DIFF {
                let diff = self.execution_diff()?;
                scope.artifacts.write(EXECUTION_DIFF, diff.as_bytes())?;
            }
        }
        Ok(())
    }

    /// Writes an artifact of `scope` and journals it as written by `step`.
    pub fn put_artifact(
        &self,
        scope: &Scope,
        step: &StepId,
        name: &str,
        content: &[u8],
    ) -> Result<PathBuf, EngineError> {
        let path = scope.artifacts.write(name, content)?;
        self.append(ExecutionEvent::ArtifactWritten {
            step: step.clone(),
            name: scope.artifacts.journal_name(name),
        })?;
        Ok(path)
    }
}
