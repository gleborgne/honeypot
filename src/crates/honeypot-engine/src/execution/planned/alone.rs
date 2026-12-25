//! The human goes on without the supervisor: HoneyPot unites the work of the agents that
//! finished, and asks which version to keep where Git cannot.

use std::sync::Arc;

use honeypot_git::Repo;

use crate::error::EngineError;
use crate::execution::agent::AgentRun;
use crate::execution::ctx::ExecutionCtx;
use crate::tools::{AgentId, AgentInfo, AgentStatus, ToolError};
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
        if !is_finished(&ctx.agents(), &run.id, &name) {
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

/// Whether the work of the worktree `name` is done: the last agent the supervisor put there
/// finished. What its own helpers finished says nothing of it.
fn is_finished(agents: &[AgentInfo], supervisor: &AgentId, name: &str) -> bool {
    agents
        .iter()
        .filter(|a| a.parent.as_ref() == Some(supervisor) && a.worktree.as_deref() == Some(name))
        .max_by_key(|a| rank(&a.id))
        .is_some_and(|a| a.status == AgentStatus::Succeeded)
}

/// The number of `dev-10`: agents are numbered in the order they were created.
fn rank(id: &AgentId) -> u64 {
    let number = id.as_str().rsplit('-').next();
    number.and_then(|n| n.parse().ok()).unwrap_or_default()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_agent_of_the_supervisor_in_a_copy_says_whether_it_is_finished() {
        let agent = |id: &str, parent: &str, status: AgentStatus| -> AgentInfo {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": "dev", "step": "build", "role": "sub_agent",
                "status": status, "repo": null, "parent": parent, "worktree": "screen",
            }))
            .unwrap()
        };
        let lead = AgentId::from("lead-1");
        let (done, failed) = (AgentStatus::Succeeded, AgentStatus::Failed);
        let is = |agents: &[AgentInfo]| is_finished(agents, &lead, "screen");
        let helped = [
            agent("dev-2", "lead-1", failed),
            agent("dev-3", "dev-2", done),
        ];
        assert!(!is(&helped), "only its helper finished");
        // Another one took it over, and 10 comes after 9.
        let again = [
            agent("dev-10", "lead-1", done),
            agent("dev-9", "lead-1", failed),
        ];
        assert!(is(&again));
        let again = [
            agent("dev-10", "lead-1", failed),
            agent("dev-9", "lead-1", done),
        ];
        assert!(!is(&again));
        assert!(!is_finished(&again, &lead, "service"));
    }
}
