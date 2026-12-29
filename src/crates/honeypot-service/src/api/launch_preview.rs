//! What a launch would do, before it is asked for (spec §7 "Before launch"). The same resolution
//! and the same checks as the launch; nothing starts, and no repository is changed.

use axum::Json;
use axum::extract::State;
use honeypot_config::ResolvedOrchestration;
use honeypot_config::launch_plan::LaunchStep;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::{LaunchEnd, ProjectId};
use honeypot_engine::WorkspaceMode;
use honeypot_git::Repo;

use serde::{Deserialize, Serialize};

use super::executions::{add_linked_repos, resolve};
use super::preflight::{self, Problem};
use super::{ApiJson, project_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// The choices of a launch. The task may not exist yet: its projects say it all.
#[derive(Deserialize)]
pub struct PreviewBody {
    harness: Option<honeypot_core::HarnessKind>,
    /// The projects of the task, the main one first.
    projects: Vec<String>,
    orchestration: String,
    /// `worktree` (default) or `current_branch`.
    #[serde(default)]
    mode: Option<WorkspaceMode>,
    /// Repositories (names from `project.yaml`); absent = all of them.
    #[serde(default)]
    repos: Option<Vec<String>>,
}

#[derive(Serialize)]
pub struct PreviewView {
    /// Every step in order, nested recipes included.
    steps: Vec<LaunchStep>,
    /// The repositories the run works in.
    repos: Vec<RepoView>,
    /// The steps certain to fail: one entry per step and repository. Empty = it can start.
    problems: Vec<Problem>,
    /// With problems: the last human review where the run can end instead.
    end: Option<LaunchEnd>,
    /// The quotas used up now: the agents wait for them, the launch is not refused.
    paused: Vec<String>,
    /// The accounts the agents of the recipe work under.
    quotas: Vec<QuotaUse>,
}

#[derive(Serialize)]
struct QuotaUse {
    quota: String,
    agents: Vec<String>,
}

/// Enough characters of a commit id to tell it from the others.
const SHORT_COMMIT: usize = 8;

#[derive(Serialize)]
struct RepoView {
    name: String,
    /// The branch checked out now; `null` when there is none.
    branch: Option<String>,
    /// The commit checked out now, shortened: the one a run starts from.
    commit: Option<String>,
}

/// `POST /launch-preview`. A POST for its body only: it changes nothing.
pub async fn preview(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<PreviewBody>,
) -> ApiResult<Json<PreviewView>> {
    let core = &state.core;
    let projects: Vec<ProjectId> = body.projects.into_iter().map(project_id).collect();
    let project = projects.first().ok_or_else(|| {
        ApiError::invalid(
            "project_required",
            "a launch needs a project: give at least one",
        )
    })?;
    let catalog = core.catalog();
    let mut resolved = resolve(&catalog, project, &body.orchestration)?;
    add_linked_repos(&catalog, project, &projects, &mut resolved);
    if let Some(kind) = body.harness
        && !resolved.set_single_agent_engine(Some(kind), None, None, None)
    {
        return Err(ApiError::invalid(
            "invalid_harness",
            "invalid harness for this launch",
        ));
    }
    let mode = body.mode.unwrap_or(WorkspaceMode::Worktree);
    let kept = body.repos.as_deref();
    let problems = preflight::problems(core, &resolved, mode, kept).await?;
    let end = problems
        .first()
        .and_then(|first| resolved.last_review_before(&first.step));
    Ok(Json(PreviewView {
        steps: resolved.launch_steps(),
        repos: branches(&resolved, kept).await?,
        problems,
        end,
        paused: paused(core, &resolved),
        quotas: quotas(core, &resolved),
    }))
}

async fn branches(
    resolved: &ResolvedOrchestration,
    kept: Option<&[String]>,
) -> ApiResult<Vec<RepoView>> {
    let repos: Vec<(String, String)> = resolved
        .project
        .repos
        .iter()
        .filter(|repo| kept.is_none_or(|kept| kept.contains(&repo.name)))
        .map(|repo| (repo.name.clone(), repo.path.clone()))
        .collect();
    // Runs git: off the async threads.
    tokio::task::spawn_blocking(move || {
        repos
            .into_iter()
            .map(|(name, path)| {
                let repo = Repo::open(path).ok();
                let repo = repo.as_ref();
                let head = repo.and_then(|repo| repo.head().ok().flatten());
                RepoView {
                    name,
                    branch: repo.and_then(|repo| repo.current_branch().ok().flatten()),
                    commit: head.map(|id| id.chars().take(SHORT_COMMIT).collect()),
                }
            })
            .collect()
    })
    .await
    .map_err(ApiError::internal)
}

fn quotas(core: &Core, resolved: &ResolvedOrchestration) -> Vec<QuotaUse> {
    let mut out: Vec<QuotaUse> = Vec::new();
    for agent in resolved.working_agents() {
        let quota = core.engine.account_for_new_work(agent.harness).to_string();
        let name = agent.name.clone();
        match out.iter_mut().find(|used| used.quota == quota) {
            Some(used) if used.agents.contains(&name) => {}
            Some(used) => used.agents.push(name),
            None => out.push(QuotaUse {
                quota,
                agents: vec![name],
            }),
        }
    }
    out
}

/// The quotas used up that hold an agent of the recipe: its own, when no replacement can work.
fn paused(core: &Core, resolved: &ResolvedOrchestration) -> Vec<String> {
    let is_paused = |agent: &ResolvedAgent| core.engine.quota_paused(agent.harness);
    let mut out: Vec<String> = Vec::new();
    for agent in resolved.working_agents() {
        let held = std::iter::successors(Some(agent), |a| a.fallback.as_deref()).all(is_paused);
        let quota = core.engine.account_for_new_work(agent.harness).to_string();
        if held && !out.contains(&quota) {
            out.push(quota);
        }
    }
    out
}
