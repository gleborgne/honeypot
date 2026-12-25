//! The run of a reviewer (spec §8, "A review by an agent"): it reads in the folders of the run
//! it reviews, which stay those of that run.

use std::sync::Arc;

use honeypot_config::ResolvedOrchestration;
use honeypot_core::projection::WorkspaceRecord;
use honeypot_core::{ExecutionEvent, ExecutionId, ExecutionStatus, ProjectId};
use honeypot_store::TaskLayout;

use crate::artifacts::ArtifactScope;
use crate::error::EngineError;
use crate::journal::Journal;
use crate::sync::lock;
use crate::workspace::Workspace;

use super::ctx::ExecutionCtx;
use super::launch::ExecutionHandle;
use super::{Engine, TaskSpec};

/// Why a review ended (the reason of `Failed`): its verdict could not be read, twice.
pub const INVALID_ANSWER: &str = "the reviewer gave its verdict twice in a wrong form";
/// Why a review ended: the reviewer stopped without a verdict, although it was reminded.
pub const NO_VERDICT: &str = "the reviewer stopped before it gave its verdict";

/// What to launch.
#[derive(Debug, Clone)]
pub struct ReviewRequest {
    /// Of the run to come: its caller may have to know it before the run ends.
    pub id: ExecutionId,
    /// What the reviewer is told, and the criteria.
    pub task: TaskSpec,
    /// From [`honeypot_config::review_run::review_run`].
    pub resolved: ResolvedOrchestration,
    pub folder: TaskLayout,
    /// Where the reviewed run works.
    pub workspace: WorkspaceRecord,
}

impl Engine {
    /// Starts a run that only reads, in the folders of another one. Nothing of it is prepared,
    /// changed or removed. Must be called from a tokio runtime.
    pub fn start_review(&self, request: ReviewRequest) -> Result<ExecutionHandle, EngineError> {
        let ReviewRequest {
            id,
            task,
            resolved,
            folder,
            workspace,
        } = request;
        if !resolved.read_only {
            return Err(EngineError::Invalid(
                "a review runs with a read-only configuration".to_owned(),
            ));
        }
        if workspace.repos.iter().any(|r| !r.workdir.is_dir()) {
            return Err(EngineError::WorkspaceGone);
        }
        let project = ProjectId::from(resolved.project.key.clone());
        let run_dir = folder.run_dir(&id);
        std::fs::create_dir_all(&run_dir).map_err(|e| EngineError::io(&run_dir, e))?;
        let reopened = Workspace::reopen(&workspace, &resolved.project.repos, &run_dir)?;
        let journal = Journal::open(
            &folder.run_events(&id),
            id.clone(),
            self.services.events.clone(),
        )?;
        journal.append(ExecutionEvent::Started {
            task: task.id.clone(),
            resolved_config: serde_json::to_value(&resolved)?,
        })?;
        let root = ArtifactScope::root(folder.run_artifacts(&id));
        if let Err(e) = crate::artifacts::sync_task_attachments(&folder.files(), &root, &task) {
            journal.append(ExecutionEvent::StatusChanged {
                status: ExecutionStatus::Failed,
                reason: Some(e.to_string()),
            })?;
            return Err(e);
        }
        let ctx = Arc::new(ExecutionCtx::new(
            id.clone(),
            project.clone(),
            task,
            resolved,
            Arc::clone(&self.services),
            journal,
            reopened,
            folder,
        ));
        lock(&self.services.executions).insert(id.clone(), Arc::clone(&ctx));
        ctx.append(ExecutionEvent::WorkspacePrepared {
            mode: workspace.mode,
            repos: workspace.repos,
        })?;
        ctx.set_status(ExecutionStatus::Running, None)?;
        let driver = Arc::clone(&ctx);
        let join = tokio::spawn(async move { super::flow::drive(driver).await });
        *lock(&ctx.abort) = Some(join.abort_handle());
        Ok(ExecutionHandle::new(id, project, ctx, join))
    }
}
