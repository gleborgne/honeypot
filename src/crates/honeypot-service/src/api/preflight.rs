//! Before a run starts (spec §7): is one of its steps certain to fail? Better to refuse than to
//! let the agents work for hours and fail at the end.

use std::path::PathBuf;
use std::sync::Arc;

use honeypot_config::ResolvedOrchestration;
use honeypot_config::model::{ActionKind, ActionStep};
use honeypot_config::resolve::ResolvedStep;
use honeypot_engine::WorkspaceMode;
use honeypot_workspace::actions::{GitHost, Lack, RemoteAction};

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

/// Refuses a run with a step certain to fail. `repos`: the names the run is limited to.
pub(super) async fn check(
    core: &Core,
    resolved: &ResolvedOrchestration,
    mode: WorkspaceMode,
    repos: Option<&[String]>,
) -> ApiResult<()> {
    let steps = remote_steps(&resolved.root.steps);
    if steps.is_empty() {
        return Ok(());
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
    let found = tokio::task::spawn_blocking(move || {
        steps.iter().find_map(|(id, step)| {
            let (repo, obstacle) = obstacle(&*git_host, step, &targets, own_branch)?;
            Some((id.clone(), repo, obstacle))
        })
    })
    .await
    .map_err(ApiError::internal)?;
    match found {
        Some((step, repo, obstacle)) => Err(refusal(&step, repo, &obstacle)),
        None => Ok(()),
    }
}

fn refusal(step: &str, repo: Option<String>, obstacle: &Obstacle) -> ApiError {
    let place = repo
        .as_ref()
        .map(|repo| format!(" in the repository {repo:?}"))
        .unwrap_or_default();
    let message = format!(
        "the step {step:?} is certain to fail{place}: {}",
        obstacle.message()
    );
    let (missing, name) = obstacle.parts();
    let mut error = ApiError::invalid("cannot_finish", message)
        .with("step", step)
        .with("missing", missing);
    if let Some(repo) = repo {
        error = error.with("repo", repo);
    }
    if let Some(name) = name {
        error = error.with("name", name);
    }
    error
}

/// The steps that need the remote, nested recipes included, in order, with their full id.
fn remote_steps(steps: &[ResolvedStep]) -> Vec<(String, ActionStep)> {
    fn walk(prefix: &str, steps: &[ResolvedStep], out: &mut Vec<(String, ActionStep)>) {
        for step in steps {
            match step {
                ResolvedStep::Action(s) => match s.action {
                    ActionKind::GitPush | ActionKind::CreatePr | ActionKind::WaitCi => {
                        out.push((format!("{prefix}{}", s.id), s.clone()));
                    }
                    ActionKind::RunCommand | ActionKind::RunChecks | ActionKind::Notify => {}
                },
                ResolvedStep::Loop(s) => walk(prefix, &s.steps, out),
                ResolvedStep::Orchestration(s) => {
                    walk(&format!("{prefix}{}.", s.id), &s.scope.steps, out);
                }
                ResolvedStep::Agent(_)
                | ResolvedStep::HumanGate(_)
                | ResolvedStep::Supervised(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    walk("", steps, &mut out);
    out
}

/// The first repository where the step cannot work, and why.
fn obstacle(
    git_host: &dyn GitHost,
    step: &ActionStep,
    targets: &[Target],
    own_branch: bool,
) -> Option<(Option<String>, Obstacle)> {
    let action = match step.action {
        ActionKind::GitPush => RemoteAction::Push,
        ActionKind::CreatePr => RemoteAction::PullRequest,
        ActionKind::WaitCi => return Some((step.repo.clone(), Obstacle::WaitCi)),
        ActionKind::RunCommand | ActionKind::RunChecks | ActionKind::Notify => return None,
    };
    if let Some(name) = &step.repo
        && !targets.iter().any(|t| t.name == *name)
    {
        return Some((Some(name.clone()), Obstacle::RepoLeftOut));
    }
    targets
        .iter()
        .filter(|t| step.repo.as_ref().is_none_or(|name| t.name == *name))
        .find_map(|t| {
            let lack = git_host.lacks(action, &t.path, own_branch)?;
            Some((Some(t.name.clone()), Obstacle::Remote(lack)))
        })
}
