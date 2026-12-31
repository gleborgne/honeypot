//! The code an agent of another machine starts from. Each machine says what git knows of its own
//! copies; the app puts both answers side by side. No code goes from one machine to the other:
//! one sends its commits to the online repository, the other takes them there.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use honeypot_config::model::RepoConfig;
use honeypot_config::{Catalog, ResolvedOrchestration};
use honeypot_core::code::{
    CodeAnswer, CodeBranch, CodeCommit, CodeHereQuestion, CodeOnline, CodeOrigin, CodePush,
    CodeQuestion, CodeRepo, ProjectOrigins, RepoOrigin, same_origin,
};
use honeypot_core::{CodeStart, ProjectId};
use honeypot_engine::{EngineError, WorkspaceMode};
use honeypot_git::{LocalCopy, Online, OwnCommit, Repo, Tip};
use jiff::Timestamp;

use super::ApiJson;
use super::config::blocking;
use super::executions::{add_linked_repos, resolve};
use super::places::action_error;
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Repositories read at the same time.
const PARALLEL: usize = 8;

/// `POST /code`: the copies a launch would work in.
pub async fn of_launch(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<CodeQuestion>,
) -> ApiResult<Json<CodeAnswer>> {
    let project = body.projects.first().ok_or_else(|| {
        ApiError::invalid(
            "project_required",
            "a launch needs a project: give at least one",
        )
    })?;
    let catalog = state.core.catalog();
    let mut resolved = resolve(&catalog, project, &body.orchestration)?;
    add_linked_repos(&catalog, project, &body.projects, &mut resolved);
    let kept = body.repos.as_deref();
    let copies: Vec<Copy> = resolved
        .project
        .repos
        .iter()
        .filter(|repo| kept.is_none_or(|kept| kept.contains(&repo.name)))
        .map(|repo| Copy {
            project: owner(&catalog, &body.projects, repo).unwrap_or_else(|| project.clone()),
            name: repo.name.clone(),
            path: repo.path.clone(),
        })
        .collect();
    let again = body.again;
    blocking(&state, move |core| {
        let repos = side_by_side(&copies, |copy| copy.read(core, again, None))?;
        Ok(Json(CodeAnswer { repos }))
    })
    .await
}

/// `POST /code/here`: the copies this machine has of the same online repositories, one at most
/// for each address, in the order asked.
pub async fn here(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<CodeHereQuestion>,
) -> ApiResult<Json<CodeAnswer>> {
    let mut copies = all_copies(&state.core.catalog());
    let rank = |copy: &Copy| {
        let hint = body.projects.iter().position(|p| *p == copy.project);
        hint.unwrap_or(usize::MAX)
    };
    copies.sort_by_key(rank);
    blocking(&state, move |core| {
        let origins = side_by_side(&copies, |copy| core.online.origin(&copy.path))?;
        let found: Vec<(&CodeOrigin, &Copy)> = body
            .origins
            .iter()
            .filter_map(|asked| {
                let at = origins.iter().position(|origin| {
                    let origin = origin.as_deref();
                    origin.is_some_and(|origin| same_origin(origin, &asked.origin))
                })?;
                Some((asked, &copies[at]))
            })
            .collect();
        let repos = side_by_side(&found, |(asked, copy)| {
            copy.read(core, body.again, asked.copy.as_deref())
        })?;
        Ok(Json(CodeAnswer { repos }))
    })
    .await
}

/// `POST /code/push`: puts online the commits the human was shown, and nothing newer.
pub async fn push(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<CodePush>,
) -> ApiResult<Json<serde_json::Value>> {
    let copy = all_copies(&state.core.catalog())
        .into_iter()
        .find(|copy| copy.project == body.project && copy.name == body.repo)
        .ok_or_else(|| {
            ApiError::not_found(
                "unknown_repo",
                format!("no repository {} in {}", body.repo, body.project),
            )
        })?;
    blocking(&state, move |core| {
        let sent = copy
            .open()?
            .push_named(&body.branch, &body.commit)
            .map_err(|e| action_error(&copy.path, e));
        core.online.forget(&copy.path);
        if sent? {
            Ok(Json(serde_json::json!({})))
        } else {
            Err(not_there(&body.repo, &body.branch, &body.commit))
        }
    })
    .await
}

/// `GET /origins`: which online repositories each added project works on.
pub async fn origins(State(state): State<AppState>) -> ApiResult<Json<Vec<ProjectOrigins>>> {
    blocking(&state, |core| added_origins(core).map(Json)).await
}

/// The online repositories of the added projects. Waits for git: never on an async thread.
pub(super) fn added_origins(core: &Core) -> ApiResult<Vec<ProjectOrigins>> {
    let added = core.global_state().projects;
    let mut copies = all_copies(&core.catalog());
    copies.retain(|copy| added.contains_key(&copy.project));
    let origins = side_by_side(&copies, |copy| core.online.origin(&copy.path))?;
    let mut out: BTreeMap<ProjectId, Vec<RepoOrigin>> =
        added.into_keys().map(|id| (id, Vec::new())).collect();
    for (copy, origin) in copies.into_iter().zip(origins) {
        let name = copy.name;
        out.entry(copy.project)
            .or_default()
            .push(RepoOrigin { name, origin });
    }
    let out = out.into_iter();
    Ok(out
        .map(|(project, repos)| ProjectOrigins { project, repos })
        .collect())
}

/// Brings the commits a run was asked to start from, from the online repositories. By name of
/// repository, for the engine.
pub(super) async fn bring(
    core: &Core,
    resolved: &ResolvedOrchestration,
    mode: WorkspaceMode,
    kept: Option<&[String]>,
    code: &[CodeStart],
) -> ApiResult<BTreeMap<String, String>> {
    if code.is_empty() {
        return Ok(BTreeMap::new());
    }
    if mode != WorkspaceMode::Worktree {
        return Err(ApiError::invalid(
            "code_needs_worktree",
            "a run starts from a chosen commit in its own worktree only",
        ));
    }
    let mut asked = Vec::with_capacity(code.len());
    for start in code {
        let repo = resolved
            .project
            .repos
            .iter()
            .filter(|repo| kept.is_none_or(|kept| kept.contains(&repo.name)))
            .find(|repo| repo.name == start.repo)
            .ok_or_else(|| EngineError::UnknownRepo(start.repo.clone()))?;
        // What it says next must not be older than what comes now.
        core.online.forget(&repo.path);
        asked.push((repo.path.clone(), start.clone()));
    }
    tokio::task::spawn_blocking(move || {
        side_by_side(&asked, |(path, start)| {
            let there = Repo::open(path)
                .map_err(super::places::git_error)?
                .bring(&start.branch, &start.commit)
                .map_err(|e| action_error(path, e).with("repo", start.repo.clone()))?;
            if there {
                Ok((start.repo.clone(), start.commit.clone()))
            } else {
                Err(not_there(&start.repo, &start.branch, &start.commit))
            }
        })?
        .into_iter()
        .collect()
    })
    .await
    .map_err(ApiError::internal)?
}

fn not_there(repo: &str, branch: &str, commit: &str) -> ApiError {
    ApiError::conflict(
        "code_not_found",
        format!("the branch {branch} of {repo} no longer has the commit {commit}"),
    )
    .with("repo", repo)
    .with("branch", branch)
}

/// A repository of a project, on this disk.
struct Copy {
    project: ProjectId,
    name: String,
    path: String,
}

impl Copy {
    fn open(&self) -> ApiResult<Repo> {
        Repo::open(&self.path).map_err(super::places::git_error)
    }

    /// `other`: the commit the copy of another machine is on.
    fn read(&self, core: &Core, again: bool, other: Option<&str>) -> CodeRepo {
        let mut out = CodeRepo {
            project: self.project.clone(),
            name: self.name.clone(),
            origin: core.online.origin(&self.path),
            online: CodeOnline::None,
            main: None,
            branch: None,
            head: None,
            branches: Vec::new(),
            changed_files: 0,
            missing: None,
        };
        let copy = match core.online.compare(&self.path, again) {
            Ok(copy) => copy,
            Err(e) => {
                // The launch says what is wrong with the folder.
                tracing::warn!(repo = %self.path, error = %e, "cannot compare with the online repository");
                return out;
            }
        };
        out.missing = other.and_then(|other| missing(&self.path, &copy, other));
        out.online = match copy.online {
            Online::Reached => CodeOnline::Reached,
            Online::Refused(why) => CodeOnline::Refused { why },
            Online::NoRemote => CodeOnline::None,
        };
        out.main = copy.main;
        out.branch = copy.branch;
        out.head = copy.head.map(commit);
        out.changed_files = copy.changed_files;
        out.branches = copy
            .branches
            .into_iter()
            .map(|b| CodeBranch {
                name: b.name,
                online: b.online.map(tip),
                here: b.here,
                local: b.local.map(tip),
                commits: b.only_here.into_iter().map(commit).collect(),
                ahead: b.ahead,
                behind: b.behind,
            })
            .collect();
        out
    }
}

/// How many commits of the usual branch `other` does not have.
fn missing(path: &str, copy: &LocalCopy, other: &str) -> Option<u32> {
    let main = copy.main.as_ref()?;
    let usual = copy.branches.iter().find(|b| b.name == *main)?;
    let online = usual.online.as_ref()?;
    Repo::open(path)
        .ok()?
        .missing_from(other, &online.id)
        .ok()?
}

fn all_copies(catalog: &Catalog) -> Vec<Copy> {
    let projects = catalog.projects.iter();
    projects
        .flat_map(|(id, entry)| {
            entry.config.value.repos.iter().map(move |repo| Copy {
                project: ProjectId::from(id.as_str()),
                name: repo.name.clone(),
                path: repo.path.clone(),
            })
        })
        .collect()
}

/// The project a repository of the run comes from.
fn owner(catalog: &Catalog, projects: &[ProjectId], repo: &RepoConfig) -> Option<ProjectId> {
    let has = |id: &&ProjectId| {
        let entry = catalog.projects.get(id.as_str());
        entry.is_some_and(|e| e.config.value.repos.iter().any(|r| r.path == repo.path))
    };
    projects.iter().find(has).cloned()
}

/// Reads several repositories at the same time, in order. Waits: never on an async thread.
fn side_by_side<T: Sync, R: Send>(items: &[T], read: impl Fn(&T) -> R + Sync) -> ApiResult<Vec<R>> {
    let read = &read;
    let mut out = Vec::with_capacity(items.len());
    for group in items.chunks(PARALLEL) {
        let done: Vec<_> = std::thread::scope(|scope| {
            let threads: Vec<_> = group
                .iter()
                .map(|item| scope.spawn(move || read(item)))
                .collect();
            threads.into_iter().map(|t| t.join()).collect()
        });
        for one in done {
            out.push(one.map_err(|_| {
                ApiError::internal(format!("one of {} repositories was not read", items.len()))
            })?);
        }
    }
    Ok(out)
}

fn commit(commit: OwnCommit) -> CodeCommit {
    CodeCommit {
        id: commit.id,
        title: commit.title,
        at: Timestamp::from_second(commit.at).ok(),
    }
}

fn tip(tip: Tip) -> CodeCommit {
    tip.commit.map(commit).unwrap_or(CodeCommit {
        id: tip.id,
        title: String::new(),
        at: None,
    })
}
