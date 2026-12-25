//! The human goes on without the supervisor: HoneyPot unites the work of the agents that
//! finished, and asks which version to keep where Git cannot.

use std::sync::Arc;

use honeypot_git::Repo;

use crate::error::EngineError;
use crate::execution::agent::AgentRun;
use crate::execution::ctx::ExecutionCtx;
use crate::tools::{AgentStatus, ToolError};
use crate::workspace::{Workspace, WorkspaceMode};

use super::versions::{Asker, integrate};

/// Waits for the agents of `run`, then merges their worktrees. What an agent that failed left
/// stays in its copy.
pub(super) async fn unite(ctx: &Arc<ExecutionCtx>, run: &AgentRun) -> Result<(), EngineError> {
    let mut changes = run.team.changes();
    while !run.team.running().is_empty() {
        if changes.changed().await.is_err() {
            break;
        }
    }
    // A supervisor that stopped in the middle of a merge leaves it open. Only in a copy of the
    // code: the folder of the human may hold work of theirs.
    if ctx.workspace.mode() == WorkspaceMode::Worktree {
        let message = "Work of the supervisor before it stopped";
        commit_all(&ctx.workspace, message).await?;
    }
    for name in ctx.worktrees_of(&run.id) {
        let finished = ctx
            .agents()
            .into_iter()
            .any(|a| a.worktree.as_deref() == Some(&*name) && a.status == AgentStatus::Succeeded);
        if !finished {
            continue;
        }
        let place = ctx.named_place(&name).map_err(told)?;
        commit_all(&place.workspace, "Work of the agent").await?;
        let asker = Asker {
            agent: &run.id,
            step: &run.step,
            slot: None,
            alone: true,
        };
        integrate(ctx, &asker, &name, true).await.map_err(told)?;
    }
    Ok(())
}

fn told(e: ToolError) -> EngineError {
    EngineError::Invalid(e.message)
}

async fn commit_all(workspace: &Arc<Workspace>, message: &'static str) -> Result<(), EngineError> {
    let workspace = Arc::clone(workspace);
    let done = tokio::task::spawn_blocking(move || {
        for repo in workspace.repos() {
            let git = Repo::open(&repo.workdir)?;
            git.abort_merge()?;
            git.commit_everything(message)?;
        }
        Ok::<_, honeypot_git::GitError>(())
    });
    match done.await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(EngineError::Invalid(e.to_string())),
        Err(e) => Err(EngineError::Invalid(e.to_string())),
    }
}
