//! A conversation the human opens with one more agent, beside the work of the task: it starts from
//! that work, as it is now.

use std::collections::BTreeMap;
use std::path::PathBuf;

use honeypot_config::ResolvedOrchestration;
use honeypot_core::WorkMode;
use honeypot_core::projection::TaskRecord;
use honeypot_engine::WorkspaceMode;

use super::agent_review::work_in;
use super::executions::StartBody;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Where the conversation starts.
struct Work {
    mode: WorkspaceMode,
    repos: Vec<String>,
    /// Worktree mode: the commit of each repository, what is not committed included.
    commits: BTreeMap<String, String>,
}

/// Points a launch that opens a conversation at the work of the task. Any other one stays as it
/// was asked.
pub(super) async fn aim(
    core: &Core,
    record: &TaskRecord,
    resolved: &ResolvedOrchestration,
    body: &mut StartBody,
) -> ApiResult<()> {
    let Some(words) = &body.chat else {
        return Ok(());
    };
    check(words, &body.orchestration)?;
    if let Some(work) = latest(core, record, resolved).await? {
        body.mode = Some(work.mode);
        body.repos = Some(work.repos);
        body.work = work.commits;
    }
    Ok(())
}

fn check(words: &str, orchestration: &str) -> ApiResult<()> {
    if words.trim().is_empty() {
        return Err(ApiError::invalid("empty_message", "the message is empty"));
    }
    if honeypot_config::single_agent(orchestration).is_none() {
        return Err(ApiError::invalid(
            "chat_of_recipe",
            "a conversation is with one agent, not with an orchestration",
        ));
    }
    Ok(())
}

/// The latest work of the task whose folders are still there. `None`: the conversation starts as
/// any run does.
async fn latest(
    core: &Core,
    record: &TaskRecord,
    resolved: &ResolvedOrchestration,
) -> ApiResult<Option<Work>> {
    let known = |name: &str| resolved.project.repos.iter().any(|repo| repo.name == name);
    let found = record.human_executions().rev().find_map(|run| {
        let workspace = core.exec_state(run)?.workspace?;
        let repos: Vec<(String, PathBuf)> = (workspace.repos.into_iter())
            .filter(|repo| known(&repo.name))
            .map(|repo| (repo.name, repo.workdir))
            .collect();
        let there = !repos.is_empty() && repos.iter().all(|(_, folder)| folder.is_dir());
        there.then(|| (run.clone(), workspace.mode, repos))
    });
    let Some((run, mode, repos)) = found else {
        return Ok(None);
    };
    let names = repos.iter().map(|(name, _)| name.clone()).collect();
    let (mode, commits) = match mode {
        // The same folder: there is nothing to bring.
        WorkMode::CurrentBranch => (WorkspaceMode::CurrentBranch, BTreeMap::new()),
        WorkMode::Worktree => {
            // Runs Git: off the async threads.
            let read = tokio::task::spawn_blocking(move || work_in(&repos, &run));
            let commits = read.await.map_err(ApiError::internal)??;
            (WorkspaceMode::Worktree, commits)
        }
    };
    Ok(Some(Work {
        mode,
        repos: names,
        commits,
    }))
}
