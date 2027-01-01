//! The places where a task works (`honeypot_workspace::places`): what git says about each one,
//! and what the human does there: commit, push. `deliver` merges, and opens pull requests.

use crate::core::lock;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::OnceCell;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::projection::TaskRecord;
use honeypot_core::{AgentRef, ProjectId, TaskId};
use honeypot_git::{ActionError, Change, GitError, Repo, WorkState};
use honeypot_workspace::places::{Place, PlaceKind, ProjectRepo, TaskRun, places_of};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::config::blocking;
use super::tasks::{release_target, unknown_task};
use super::{ApiJson, task_id};
use crate::AppState;
use crate::core::{Core, Frame};
use crate::error::{ApiError, ApiResult};

/// Places read at the same time: each one runs a few git commands.
const PARALLEL: usize = 2;
static LISTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// Only overlapping requests share a scan. The weak reference cannot retain a
/// result after its last reader leaves, even if a request is cancelled.
#[derive(Default)]
pub(crate) struct PlaceReads(Mutex<Weak<OnceCell<PlaceList>>>);

impl PlaceReads {
    fn join(&self) -> Arc<OnceCell<PlaceList>> {
        let mut current = lock(&self.0);
        if let Some(scan) = current.upgrade()
            && !scan.initialized()
        {
            return scan;
        }
        let scan = Arc::new(OnceCell::new());
        *current = Arc::downgrade(&scan);
        scan
    }

    pub(super) fn invalidate(&self) {
        *lock(&self.0) = Weak::new();
    }
}

#[derive(Clone, Serialize)]
pub struct PlaceList {
    places: Vec<PlaceView>,
}

#[derive(Clone, Serialize)]
struct PlaceView {
    id: String,
    kind: &'static str,
    name: String,
    project: ProjectId,
    path: String,
    /// `null` without git.
    git: Option<GitView>,
}

#[derive(Clone, Default, Serialize)]
struct GitView {
    branch: Option<String>,
    main: Option<String>,
    files: Vec<FileView>,
    commits: Vec<CommitView>,
    unpushed: u32,
    pushed: u32,
    to_merge: u32,
    behind_main: u32,
    has_remote: bool,
    agents: Vec<AgentRef>,
    /// The code as it is now: sent back by who decides on it.
    revision: String,
    /// The site of the repository takes pull requests from this machine.
    can_propose: bool,
    /// The address of the one opened from HoneyPot for this branch.
    pull_request: Option<String>,
    error: Option<String>,
}

#[derive(Clone, Serialize)]
struct FileView {
    path: String,
    change: &'static str,
    added: u32,
    removed: u32,
}

#[derive(Clone, Serialize)]
struct CommitView {
    id: String,
    short: String,
    title: String,
    author: String,
    at: Timestamp,
    pushed: bool,
}

#[derive(Deserialize)]
pub struct PlacePath {
    pub(super) task: String,
    pub(super) place: String,
}

#[derive(Deserialize)]
pub struct CommitBody {
    #[serde(default)]
    message: String,
}

impl From<WorkState> for GitView {
    fn from(state: WorkState) -> Self {
        Self {
            branch: state.branch,
            main: state.main,
            files: state
                .files
                .into_iter()
                .map(|f| FileView {
                    path: f.path,
                    change: match f.change {
                        Change::Added => "added",
                        Change::Modified => "modified",
                        Change::Deleted => "deleted",
                        Change::Renamed => "renamed",
                        Change::Conflicted => "conflicted",
                    },
                    added: f.added,
                    removed: f.removed,
                })
                .collect(),
            commits: state
                .commits
                .into_iter()
                .map(|c| CommitView {
                    id: c.id,
                    short: c.short,
                    title: c.title,
                    author: c.author,
                    at: Timestamp::from_second(c.at).unwrap_or(Timestamp::UNIX_EPOCH),
                    pushed: c.pushed,
                })
                .collect(),
            unpushed: state.unpushed,
            pushed: state.pushed,
            to_merge: state.to_merge,
            behind_main: state.behind_main,
            has_remote: state.has_remote,
            agents: Vec::new(),
            revision: String::new(),
            can_propose: false,
            pull_request: None,
            error: None,
        }
    }
}

pub(super) fn record_of(core: &Core, task: &TaskId) -> ApiResult<TaskRecord> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    Ok(record.clone())
}

/// The directories of a task: the only ones its routes reach.
pub(crate) fn task_places(core: &Core, task: &TaskId) -> ApiResult<Vec<Place>> {
    Ok(places_in(core, &record_of(core, task)?))
}

fn places_in(core: &Core, record: &TaskRecord) -> Vec<Place> {
    let catalog = core.catalog();
    let projects: Vec<ProjectRepo> = record
        .projects
        .iter()
        .filter_map(|id| Some((id, catalog.projects.get(id.as_str())?)))
        .flat_map(|(id, entry)| {
            let config = &entry.config.value;
            config.repos.iter().map(move |repo| ProjectRepo {
                project: id.clone(),
                project_name: config.name.clone(),
                repo: repo.name.clone(),
                // An absolute path stays as it is.
                dir: entry.home_dir.join(&repo.path),
            })
        })
        .collect();
    let runs: Vec<TaskRun> = record
        .executions
        .iter()
        .filter_map(|run| {
            Some(TaskRun {
                project: run.project.clone(),
                target: release_target(core, &run.execution)?,
            })
        })
        .collect();
    places_of(&projects, &runs)
}

/// The place `id` of the task: 404 for anything else.
pub(super) fn find_place(core: &Core, task: &TaskId, id: &str) -> ApiResult<Place> {
    task_places(core, task)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| ApiError::not_found("unknown_place", format!("no place {id} in {task}")))
}

/// The live agents, each with the directories it works in.
fn live_agents(core: &Core, record: &TaskRecord) -> Vec<(AgentRef, Vec<PathBuf>)> {
    let mut found = Vec::new();
    for run in &record.executions {
        let mut live = core.engine.agents(&run.execution);
        live.retain(|a| a.status.is_live());
        if live.is_empty() {
            continue;
        }
        let Some(state) = core.exec_state(&run.execution) else {
            continue;
        };
        for agent in live {
            let wanted = |name: &str| agent.repo.as_deref().is_none_or(|repo| repo == name);
            let dirs = match &agent.worktree {
                Some(name) => state
                    .worktrees
                    .iter()
                    .filter(|w| w.name == *name)
                    .flat_map(|w| &w.repos)
                    .filter(|r| wanted(&r.name))
                    .map(|r| r.workdir.clone())
                    .collect(),
                None => state
                    .workspace
                    .iter()
                    .flat_map(|w| &w.repos)
                    .filter(|r| wanted(&r.name))
                    .map(|r| r.workdir.clone())
                    .collect(),
            };
            let agent = AgentRef {
                execution: run.execution.clone(),
                agent: agent.id.to_string(),
            };
            found.push((agent, dirs));
        }
    }
    found
}

/// The live agents that work in a place.
pub(super) fn agents_in(core: &Core, record: &TaskRecord, place: &Place) -> Vec<AgentRef> {
    at_work(&live_agents(core, record), place)
}

fn at_work(agents: &[(AgentRef, Vec<PathBuf>)], place: &Place) -> Vec<AgentRef> {
    let here = (agents.iter()).filter(|(_, dirs)| dirs.iter().any(|dir| place.holds(dir)));
    here.map(|(agent, _)| agent.clone()).collect()
}

/// What git says, with the code as it was read.
fn read(place: &Place) -> Result<GitView, GitError> {
    let repo = Repo::open(&place.dir)?;
    let state = repo.work_state()?;
    let revision = super::deliver::revision(&repo, &state);
    Ok(GitView {
        revision,
        ..GitView::from(state)
    })
}

fn view(
    core: &Core,
    record: &TaskRecord,
    place: &Place,
    agents: &[(AgentRef, Vec<PathBuf>)],
) -> PlaceView {
    let git = place.is_git.then(|| {
        let mut git = read(place).unwrap_or_else(|e| GitView {
            error: Some(e.to_string()),
            ..GitView::default()
        });
        git.agents = at_work(agents, place);
        git.can_propose = super::deliver::can_propose(core, place);
        let branch = git.branch.as_deref();
        let opened = branch.and_then(|branch| record.pull_request_of(&place.name, branch));
        git.pull_request = opened.map(str::to_owned);
        git
    });
    PlaceView {
        id: place.id.clone(),
        kind: match place.kind {
            PlaceKind::Project => "project",
            PlaceKind::Worktree => "worktree",
        },
        name: place.name.clone(),
        project: place.project.clone(),
        path: place.shown_dir(),
        git,
    }
}

/// `GET /tasks/{t}/places`.
pub async fn list(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<PlaceList>> {
    let task = task_id(task);
    let scan = state.core.task(&task)?.places.join();
    scan.get_or_try_init(|| scan_places(state, task)).await?;
    let list = Arc::unwrap_or_clone(scan)
        .into_inner()
        .expect("initialized above");
    Ok(Json(list))
}

async fn scan_places(state: AppState, task: TaskId) -> ApiResult<PlaceList> {
    let permit = LISTS.acquire().await.map_err(ApiError::internal)?;
    blocking(&state, move |core| {
        let _permit = permit;
        let record = record_of(core, &task)?;
        let places = places_in(core, &record);
        let agents = live_agents(core, &record);
        let mut views = Vec::with_capacity(places.len());
        for group in places.chunks(PARALLEL) {
            let read: Vec<_> = std::thread::scope(|scope| {
                let threads: Vec<_> = group
                    .iter()
                    .map(|place| scope.spawn(|| view(core, &record, place, &agents)))
                    .collect();
                threads.into_iter().map(|t| t.join()).collect()
            });
            for one in read {
                views.push(one.map_err(|_| {
                    ApiError::internal(format!("cannot read the places of {task}"))
                })?);
            }
        }
        Ok(PlaceList { places: views })
    })
    .await
}

/// Does something in a place, then tells every client to read it again.
async fn act<T: Send + 'static>(
    state: &AppState,
    path: PlacePath,
    action: impl FnOnce(&Repo) -> Result<T, ActionError> + Send + 'static,
) -> ApiResult<T> {
    let task = task_id(path.task);
    let of = task.clone();
    let done = blocking(state, move |core| {
        let place = find_place(core, &task, &path.place)?;
        let done = open_repo(&place)
            .and_then(|repo| action(&repo).map_err(|e| action_error(&place.shown_dir(), e)));
        changed(core, &task);
        done
    })
    .await;
    crate::file_count::recount(&state.core, &of);
    done
}

/// Tells every client to read the places again. Even after a failure: a refused commit may have
/// staged files, a push stopped too late may be there.
pub(super) fn changed(core: &Core, task: &TaskId) {
    if let Ok(runtime) = core.task(task) {
        runtime.places.invalidate();
    }
    core.publish(Frame::PlacesChanged { task: task.clone() });
}

/// `POST /tasks/{t}/places/{p}/commit`.
pub async fn commit(
    State(state): State<AppState>,
    Path(path): Path<PlacePath>,
    ApiJson(body): ApiJson<CommitBody>,
) -> ApiResult<Json<serde_json::Value>> {
    act(&state, path, move |repo| repo.commit_all(&body.message)).await?;
    Ok(Json(serde_json::json!({})))
}

/// `POST /tasks/{t}/places/{p}/push`.
pub async fn push(
    State(state): State<AppState>,
    Path(path): Path<PlacePath>,
) -> ApiResult<Json<serde_json::Value>> {
    let task = task_id(path.task.clone());
    act(&state, path, Repo::push_branch).await?;
    // Its pull request has new commits: its tests start again.
    let projects = record_of(&state.core, &task)?.projects;
    let core = Arc::clone(&state.core);
    tokio::spawn(async move {
        for project in projects {
            if let Err(e) = crate::pulls::refresh(&core, &project).await {
                tracing::debug!(%project, error = %e.message, "pull requests after a push");
            }
        }
    });
    Ok(Json(serde_json::json!({})))
}

/// The repository of a place: 409 for a folder without git.
pub(super) fn open_repo(place: &Place) -> ApiResult<Repo> {
    if !place.is_git {
        return Err(ApiError::conflict(
            "not_a_repository",
            format!("{} is not a git repository", place.shown_dir()),
        ));
    }
    Repo::open(&place.dir).map_err(git_error)
}

pub(super) fn git_error(error: GitError) -> ApiError {
    ApiError::conflict("git_failed", error.to_string())
}

pub(super) fn action_error(dir: &str, error: ActionError) -> ApiError {
    let why = error.to_string();
    match error {
        ActionError::EmptyMessage => ApiError::invalid("empty_message", why),
        ActionError::NothingToCommit => ApiError::conflict("nothing_to_commit", why),
        ActionError::NoIdentity => ApiError::conflict("no_git_identity", why),
        ActionError::ConflictedFiles(files) => {
            ApiError::conflict("conflicted_files", why).with("files", files)
        }
        ActionError::CommitRefused(_) => ApiError::conflict("commit_refused", why),
        ActionError::DetachedHead => ApiError::conflict("detached_head", why),
        ActionError::NoRemote => ApiError::conflict("no_remote", why),
        ActionError::PushRejected(_) => ApiError::conflict("push_rejected", why),
        ActionError::PushFailed(_) => ApiError::conflict("push_failed", why),
        ActionError::FetchFailed(_) => ApiError::conflict("fetch_failed", why),
        ActionError::TimedOut(_) => ApiError::conflict("git_timeout", why),
        ActionError::UncommittedChanges => {
            ApiError::conflict("uncommitted_changes", why).with("path", dir)
        }
        ActionError::NoMain => ApiError::conflict("no_main", why),
        ActionError::OnMain => ApiError::conflict("on_main", why),
        ActionError::TargetDirty(path) => {
            ApiError::conflict("target_dirty", why).with("path", path)
        }
        ActionError::Git(error) => git_error(error),
    }
}

#[test]
fn scans_are_shared_only_while_in_flight() {
    let reads = PlaceReads::default();
    let first = reads.join();
    for _ in 1..4 {
        assert!(Arc::ptr_eq(&first, &reads.join()));
    }
    reads.invalidate();
    let next = reads.join();
    assert!(!Arc::ptr_eq(&first, &next));
    assert!(next.set(PlaceList { places: Vec::new() }).is_ok());
    assert!(!Arc::ptr_eq(&next, &reads.join()));
}
