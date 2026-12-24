//! Before a run starts (spec §7): which of its steps are certain to fail? Better to refuse than to
//! let the agents work for hours and fail at the end. The preview (`launch_preview.rs`) and every
//! launch ask here, so that they never disagree.

use std::path::PathBuf;
use std::sync::Arc;

use honeypot_config::ResolvedOrchestration;
use honeypot_config::launch_plan::{LaunchStep, LaunchStepKind};
use honeypot_core::LaunchEnd;
use honeypot_engine::WorkspaceMode;
use honeypot_workspace::actions::{GitHost, Lack, RemoteAction};
use serde::Serialize;

use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// A repository the run works in.
struct Target {
    name: String,
    path: PathBuf,
}

/// Why a step can never succeed.
#[derive(Debug, PartialEq, Eq)]
enum Obstacle {
    /// Nothing waits for the CI yet.
    WaitCi,
    /// The step names a repository the run leaves out.
    RepoLeftOut,
    Remote(Lack),
}

impl Obstacle {
    /// The stable name of the reason, and what it is about (a host, a program): the clients
    /// make their sentence with them.
    fn parts(&self) -> (&'static str, Option<&str>) {
        match self {
            Self::WaitCi => ("wait_ci", None),
            Self::RepoLeftOut => ("repo_left_out", None),
            Self::Remote(Lack::NoRemote) => ("no_remote", None),
            Self::Remote(Lack::LocalFolder) => ("local_folder", None),
            Self::Remote(Lack::UnsupportedHost { host }) => ("unsupported_host", Some(host)),
            Self::Remote(Lack::MissingProgram { program }) => ("missing_program", Some(program)),
        }
    }

    fn message(&self) -> String {
        match self {
            Self::WaitCi => "waiting for the CI is not supported yet".to_owned(),
            Self::RepoLeftOut => "the run leaves this repository out".to_owned(),
            Self::Remote(lack) => lack.to_string(),
        }
    }
}

/// A step that cannot succeed in a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Problem {
    /// Full id of the step.
    pub step: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    repo: Option<String>,
    missing: &'static str,
    /// What is missing or not supported: a host, a program.
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip)]
    message: String,
}

impl Problem {
    fn new(step: &str, repo: Option<String>, obstacle: &Obstacle) -> Self {
        let (missing, name) = obstacle.parts();
        Self {
            step: step.to_owned(),
            repo,
            missing,
            name: name.map(str::to_owned),
            message: obstacle.message(),
        }
    }
}

/// Every step certain to fail, in the order of the recipe, once per repository where it fails.
/// `repos`: the names the run is limited to. Only reads the repositories.
pub(super) async fn problems(
    core: &Core,
    resolved: &ResolvedOrchestration,
    mode: WorkspaceMode,
    repos: Option<&[String]>,
) -> ApiResult<Vec<Problem>> {
    let mut steps = resolved.launch_steps();
    steps.retain(|s| {
        matches!(
            s.kind,
            LaunchStepKind::GitPush | LaunchStepKind::CreatePr | LaunchStepKind::WaitCi
        )
    });
    if steps.is_empty() {
        return Ok(Vec::new());
    }
    let targets: Vec<Target> = resolved
        .project
        .repos
        .iter()
        .filter(|repo| repos.is_none_or(|kept| kept.contains(&repo.name)))
        .map(|repo| Target {
            name: repo.name.clone(),
            path: PathBuf::from(&repo.path),
        })
        .collect();
    let git_host = Arc::clone(&core.git_host);
    let own_branch = mode == WorkspaceMode::Worktree;
    // Reading the remotes runs git: off the async threads.
    tokio::task::spawn_blocking(move || {
        steps
            .iter()
            .flat_map(|step| obstacles(&*git_host, step, &targets, own_branch))
            .collect()
    })
    .await
    .map_err(ApiError::internal)
}

/// Refuses a run with a step certain to fail.
pub(super) async fn check(
    core: &Core,
    resolved: &ResolvedOrchestration,
    mode: WorkspaceMode,
    repos: Option<&[String]>,
) -> ApiResult<()> {
    let found = problems(core, resolved, mode, repos).await?;
    if found.is_empty() {
        Ok(())
    } else {
        Err(refusal(&found))
    }
}

/// The plan a run is frozen with: the whole recipe, or the one the human accepted to end at a
/// review. That choice is compared with the recipe as it is now: what is left out must be exactly
/// what they saw, and the review must be the last one before the first step that cannot work.
pub(super) async fn confirmed(
    core: &Core,
    resolved: ResolvedOrchestration,
    mode: WorkspaceMode,
    repos: Option<&[String]>,
    end: Option<&LaunchEnd>,
) -> ApiResult<ResolvedOrchestration> {
    let Some(end) = end else {
        check(core, &resolved, mode, repos).await?;
        return Ok(resolved);
    };
    let changed = || {
        ApiError::conflict(
            "plan_changed",
            "the steps left out are not those that were confirmed: look at the plan again",
        )
    };
    let (short, now) = resolved.ending_at(&end.at).ok_or_else(changed)?;
    if now != *end {
        return Err(changed());
    }
    check(core, &short, mode, repos).await?;
    // No problem any more (a program installed since then): the human still chose to end there.
    let found = problems(core, &resolved, mode, repos).await?;
    if let Some(first) = found.first()
        && resolved.last_review_before(&first.step).as_ref() != Some(end)
    {
        return Err(changed());
    }
    Ok(short)
}

/// The fields of the first problem, then all of them under `problems`.
fn refusal(found: &[Problem]) -> ApiError {
    let lines: Vec<String> = found
        .iter()
        .map(|p| {
            let place = p
                .repo
                .as_ref()
                .map(|repo| format!(" in the repository {repo:?}"))
                .unwrap_or_default();
            format!(
                "the step {:?} is certain to fail{place}: {}",
                p.step, p.message
            )
        })
        .collect();
    let mut error = ApiError::invalid("cannot_finish", lines.join("; "));
    if let Some(first) = found.first() {
        error = error
            .with("step", first.step.as_str())
            .with("missing", first.missing);
        if let Some(repo) = &first.repo {
            error = error.with("repo", repo.as_str());
        }
        if let Some(name) = &first.name {
            error = error.with("name", name.as_str());
        }
    }
    error.with("problems", serde_json::json!(found))
}

/// The repositories where the step cannot work, and why.
fn obstacles(
    git_host: &dyn GitHost,
    step: &LaunchStep,
    targets: &[Target],
    own_branch: bool,
) -> Vec<Problem> {
    let action = match step.kind {
        LaunchStepKind::GitPush => RemoteAction::Push,
        LaunchStepKind::CreatePr => RemoteAction::PullRequest,
        LaunchStepKind::WaitCi => {
            return vec![Problem::new(&step.id, step.repo.clone(), &Obstacle::WaitCi)];
        }
        _ => return Vec::new(),
    };
    if let Some(name) = &step.repo
        && !targets.iter().any(|t| t.name == *name)
    {
        let repo = Some(name.clone());
        return vec![Problem::new(&step.id, repo, &Obstacle::RepoLeftOut)];
    }
    targets
        .iter()
        .filter(|t| step.repo.as_ref().is_none_or(|name| t.name == *name))
        .filter_map(|t| {
            let lack = git_host.lacks(action, &t.path, own_branch)?;
            let repo = Some(t.name.clone());
            Some(Problem::new(&step.id, repo, &Obstacle::Remote(lack)))
        })
        .collect()
}
