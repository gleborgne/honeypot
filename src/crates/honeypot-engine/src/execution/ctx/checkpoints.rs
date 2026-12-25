//! Checkpoints of the code, and artifacts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use honeypot_core::{ExecutionEvent, StepId};
use honeypot_workspace::marks;

use crate::artifacts::EXECUTION_DIFF;
use crate::error::EngineError;
use crate::sync::lock;
use crate::workspace::WorkspaceMode;

use super::{ExecutionCtx, Scope};

impl ExecutionCtx {
    // -----------------------------------------------------------------------
    // Checkpoints and artifacts
    // -----------------------------------------------------------------------

    pub async fn checkpoint(&self, step: &StepId) -> Result<(), EngineError> {
        self.settle_point_marks().await;
        let known: BTreeSet<String> = self.journal.with_state(|state| {
            let repos = state.checkpoints.iter();
            repos.map(|c| c.repo.clone()).collect()
        });
        for r in self.workspace.checkpoint(self.id.as_str(), step.as_str())? {
            self.append(ExecutionEvent::Checkpoint {
                step: step.clone(),
                repo: r.repo,
                git_ref: r.git_ref,
            })?;
        }
        // The step may run again, and take its checkpoint again: the code before the run is
        // kept apart, to show all that the run changed.
        let first = self.workspace.places().into_iter().map(|p| p.repo);
        let first: Vec<String> = first.filter(|repo| !known.contains(repo)).collect();
        self.workspace
            .keep_start(self.id.as_str(), step.as_str(), &first)?;
        Ok(())
    }

    /// [`Self::restore`] once the code of the points is kept.
    pub async fn restore_settled(&self, step: &StepId) -> Result<(), EngineError> {
        self.settle_point_marks().await;
        self.restore(step)
    }

    /// Puts the code back to the checkpoint taken before `step` (where one exists). For a run
    /// whose agents work, see [`Self::restore_settled`].
    pub fn restore(&self, step: &StepId) -> Result<(), EngineError> {
        let known = self
            .journal
            .with_state(|state| state.checkpoints.iter().any(|c| c.step == *step));
        if !known {
            return Ok(());
        }
        // Until the code is back: an agent the human writes to works on the code of after.
        let hold = self.hold_gate();
        self.suspend_gate(&hold)?;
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
            .filter(|c| c.id != self.id && !c.resolved.read_only)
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
        let mut starts = BTreeMap::new();
        for place in self.workspace.places() {
            let first = bases.get(&place.repo).map(String::as_str);
            if let Some(start) = marks::start_ref(&place.workdir, self.id.as_str(), first)? {
                starts.insert(place.repo, start);
            }
        }
        let bases = starts;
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
