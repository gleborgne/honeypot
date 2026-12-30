//! What there is to review in a run (spec §8 "Reviewing the result"): all its changes, those since
//! the last review, and the files changed by hand while the gate waits. [`guide`] shows them
//! request by request, [`decision`] takes the answer.

use std::collections::BTreeMap;
use std::path::Path as FsPath;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use honeypot_config::ResolvedOrchestration;
use honeypot_config::model::{OnReject, RepoConfig};
use honeypot_config::resolve::ResolvedStep;
use honeypot_core::projection::ExecutionState;
use honeypot_core::{
    ExecutionId, ExecutionStatus, RepoEdits, RepoMark, RequestId, ReviewNote, StepId, WorkMode,
};
use honeypot_engine::EngineError;
use honeypot_engine::lost::Traces;
use honeypot_engine::marks::{self, Base, Place, RepoSince};
use honeypot_git::Repo;
use honeypot_workspace::WorkspaceError;
use jiff::Timestamp;
use serde::Serialize;

use super::executions::lookup;
use super::{ApiQuery, execution_id};
use crate::AppState;
use crate::core::{Core, ExecRef};
use crate::error::{ApiError, ApiResult};

pub mod decision;
pub(super) mod delivery;
pub mod guide;
pub(in crate::api) mod issued;
mod request_diff;
mod words;

pub use issued::Issued;
pub use words::Words;

#[derive(Serialize)]
pub struct ReviewView {
    /// The review or question that waits; `null` without one.
    request: Option<RequestId>,
    /// To send back as `seen` with the answer. `null` when no gate waits, or when an agent
    /// works for the human on what there is to review.
    revision: Option<String>,
    /// The run works directly on the branch: another program may have made these edits.
    shared: bool,
    /// Asking for corrections takes the code back: the edits are put aside.
    puts_aside: bool,
    /// What changed since the gate opened, by repository.
    hand_edits: Vec<RepoEdits>,
    /// All that asking for corrections takes out of the code, by repository: these edits, and
    /// those made before the gate opened again. Empty when the code does not go back.
    leaves_code: Vec<RepoEdits>,
    last_review: Option<LastReviewView>,
}

#[derive(Serialize)]
struct LastReviewView {
    at: Timestamp,
    message: Option<String>,
    comments: Vec<ReviewNote>,
    /// What each repository is compared with in `diff`.
    repos: Vec<RepoSince>,
    /// The changes since that review; all of them where its code is gone.
    diff: String,
}

/// `GET /executions/{e}/review`.
pub async fn get(
    State(state): State<AppState>,
    Path(execution): Path<String>,
) -> ApiResult<Json<ReviewView>> {
    let core = &state.core;
    let id = execution_id(execution);
    let (exec, st) = lookup(core, &id)?;
    let engine = core.engine.clone();
    let run = id.clone();
    let gate = blocking(move || match engine.state(&run) {
        Some(_) => Ok(engine.gate_edits(&run)?),
        // Nothing waits in a run that is over.
        None => Ok(None),
    })
    .await?;
    let asked = st
        .pending
        .iter()
        .find(|(_, p)| p.kind.waiting_status() == ExecutionStatus::WaitingReview)
        .or_else(|| {
            let step = gate.as_ref().map(|gate| &gate.step);
            st.pending.iter().find(|(_, p)| Some(&p.step) == step)
        })
        .map(|(request, pending)| (request.clone(), pending.step.clone()));
    let back_to = asked
        .as_ref()
        .filter(|_| gate.as_ref().is_some_and(|gate| !gate.crowded))
        .and_then(|(_, step)| goes_back_to(&st, step));
    let last = match st.gates.last_review.clone() {
        Some(review) => {
            let (repos, diff) = since(&id, &exec, &st, review.repos).await?;
            Some(LastReviewView {
                at: review.at,
                message: review.message,
                comments: review.comments,
                repos,
                diff,
            })
        }
        None => None,
    };
    let shared = gate.as_ref().is_some_and(|gate| gate.shared);
    let revision = gate.as_ref().map(|gate| gate.edits.revision.clone());
    if let Some(revision) = &revision {
        core.issued.note_revision(&exec.task, revision);
    }
    let hand_edits = gate.map(|gate| gate.edits.repos).unwrap_or_default();
    Ok(Json(ReviewView {
        request: asked.map(|(request, _)| request),
        puts_aside: back_to.is_some(),
        leaves_code: back_to
            .map(|step| st.gates.would_leave(&st.checkpoints, &step, &hand_edits))
            .unwrap_or_default(),
        shared,
        revision,
        hand_edits,
        last_review: last,
    }))
}

/// The step whose checkpoint a rejection at the gate `step` puts the code back to. `None` when
/// the code stays as it is.
fn goes_back_to(state: &ExecutionState, step: &StepId) -> Option<StepId> {
    /// `path` is that of the gate from here, and so is the answer.
    fn find(steps: &[ResolvedStep], path: &str) -> Option<String> {
        steps.iter().find_map(|step| match step {
            ResolvedStep::HumanGate(gate) if gate.id == path && gate.rollback => {
                match &gate.on_reject {
                    OnReject::Goto(target) => Some(target.clone()),
                    OnReject::Abort => None,
                }
            }
            ResolvedStep::Loop(inner) => find(&inner.steps, path),
            ResolvedStep::Orchestration(sub) => {
                let rest = path.strip_prefix(&sub.id)?.strip_prefix('.')?;
                Some(format!("{}.{}", sub.id, find(&sub.scope.steps, rest)?))
            }
            _ => None,
        })
    }
    let plan: ResolvedOrchestration = serde_json::from_value(state.resolved_config.clone()).ok()?;
    let target = StepId::from(find(&plan.root.steps, step.as_str())?);
    let saved = state.checkpoints.iter().any(|c| c.step == target);
    saved.then_some(target)
}

/// `GET /executions/{e}/diff`: unified diff of the repositories of the execution against the
/// code before its first step; between two snapshots of a request of the guide with `from`.
pub async fn diff(
    State(state): State<AppState>,
    Path(execution): Path<String>,
    ApiQuery(query): ApiQuery<Vec<(String, String)>>,
) -> ApiResult<Response> {
    let core = &state.core;
    let id = execution_id(execution);
    let (exec, st) = lookup(core, &id)?;
    let text = match request_diff::Between::read(query)? {
        None => diff_of(&id, &exec, &st).await?,
        Some(between) => {
            let core = Arc::clone(core);
            blocking(move || request_diff::text(&core, &exec, &id, &st, &between)).await?
        }
    };
    let mut response = text.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    Ok(response)
}

/// How many repositories are read at the same time.
const REPOS_AT_ONCE: usize = 4;

/// The repositories of a run, and the first checkpoint of each.
struct Compared {
    execution: ExecutionId,
    places: Vec<Place>,
    first: BTreeMap<String, String>,
}

impl Compared {
    fn new(id: &ExecutionId, exec: &ExecRef, st: &ExecutionState) -> Self {
        let repos: Vec<RepoConfig> = st
            .resolved_config
            .get("project")
            .and_then(|p| p.get("repos"))
            .cloned()
            .and_then(|r| serde_json::from_value(r).ok())
            .unwrap_or_default();
        let mut first: BTreeMap<String, String> = BTreeMap::new();
        for c in &st.checkpoints {
            first
                .entry(c.repo.clone())
                .or_insert_with(|| c.git_ref.clone());
        }
        let worktrees = exec
            .folder
            .worktree(&honeypot_store::TaskLayout::run_worktree_name(id));
        let record = st.workspace.as_ref();
        let shared = record.is_some_and(|record| record.mode == WorkMode::CurrentBranch);
        let traces = Traces {
            execution: id.as_str(),
            marks: st.gates.marks(),
        };
        let places = repos
            .into_iter()
            .filter_map(|repo| {
                let known = record.and_then(|r| r.repos.iter().find(|r| r.name == repo.name));
                let source = FsPath::new(&repo.path);
                if shared {
                    // Only the repositories that got a checkpoint were selected.
                    let selected = first.contains_key(&repo.name);
                    return selected.then(|| Place::here(&repo.name, source));
                }
                let worktree = worktrees.join(&repo.name);
                let workdir = known.map_or(&worktree, |known| &known.workdir);
                let branch = known.and_then(|known| known.branch.as_deref());
                let place = Place::of_worktree(&repo.name, source, workdir, branch, traces);
                // A repository the run did not take has no folder either.
                (!place.is_lost() || first.contains_key(&repo.name)).then_some(place)
            })
            .collect();
        Self {
            execution: id.clone(),
            places,
            first,
        }
    }

    /// The diff of every repository, `base` naming what to compare it with (its first
    /// checkpoint when it does not). Several are read at once: each one starts a few Git
    /// processes, and a task over ten repositories would wait for them one by one.
    fn diff(&self, base: impl Fn(&Place) -> Option<String> + Sync) -> ApiResult<String> {
        let mut out = String::new();
        for group in self.places.chunks(REPOS_AT_ONCE) {
            let read: Vec<_> = std::thread::scope(|scope| {
                let threads: Vec<_> = { group.iter() }
                    .map(|place| scope.spawn(|| self.diff_in(place, base(place))))
                    .collect();
                threads.into_iter().map(|thread| thread.join()).collect()
            });
            for (place, diff) in group.iter().zip(read) {
                let diff = diff.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
                let Some(diff) = diff else { continue };
                if self.places.len() > 1 {
                    out.push_str(&format!("# repository: {}\n", place.repo));
                }
                out.push_str(&diff);
            }
        }
        Ok(out)
    }

    /// `None`: a repository without any commit.
    fn diff_in(&self, place: &Place, base: Option<String>) -> ApiResult<Option<String>> {
        let git = Repo::open(&place.workdir).map_err(ApiError::internal)?;
        let base = match base {
            Some(base) => Some(base),
            None => self.start(place)?,
        };
        if base.is_none() && git.head().map_err(ApiError::internal)?.is_none() {
            return Ok(None);
        }
        // Closing the task removes the checkpoints: nothing left to compare with.
        if let Some(base) = &base
            && !git.holds_tree(base).map_err(ApiError::internal)?
        {
            return Err(ApiError::conflict(
                "diff_gone",
                "the checkpoints of this run were removed when its task was closed",
            ));
        }
        place.diff(&git, base.as_deref()).map(Some).map_err(unread)
    }

    fn start(&self, place: &Place) -> ApiResult<Option<String>> {
        let first = self.first.get(&place.repo).map(String::as_str);
        marks::start_ref(&place.workdir, self.execution.as_str(), first).map_err(ApiError::internal)
    }
}

/// `places` in the order the engine names them in a revision. `None`: the run has no folder yet,
/// or one of its repositories is not there any more.
fn in_order(state: &ExecutionState, places: &[Place]) -> Option<Vec<Place>> {
    let repos = &state.workspace.as_ref()?.repos;
    let place = |name: &str| places.iter().find(|p| p.repo == name).cloned();
    repos.iter().map(|repo| place(&repo.name)).collect()
}

/// [`in_order`] for the run `id`.
pub(super) fn places_in_order(core: &Core, id: &ExecutionId) -> Option<Vec<Place>> {
    let state = core.exec_state(id)?;
    let run = Compared::new(id, &core.exec_ref(id)?, &state);
    in_order(&state, &run.places)
}

pub(super) async fn diff_of(
    id: &ExecutionId,
    exec: &ExecRef,
    st: &ExecutionState,
) -> ApiResult<String> {
    let run = Compared::new(id, exec, st);
    blocking(move || run.diff(|_| None)).await
}

/// All the changes of a run, or those since `bases` (what each repository held, by name).
/// Reads Git: off the async threads.
pub(super) fn changes_of(
    id: &ExecutionId,
    exec: &ExecRef,
    st: &ExecutionState,
    bases: Option<&BTreeMap<String, String>>,
) -> ApiResult<String> {
    let run = Compared::new(id, exec, st);
    run.diff(|place| bases?.get(&place.repo).cloned())
}

/// The changes since the last review, whose code is `marks`.
async fn since(
    id: &ExecutionId,
    exec: &ExecRef,
    st: &ExecutionState,
    marks: Vec<RepoMark>,
) -> ApiResult<(Vec<RepoSince>, String)> {
    let run = Compared::new(id, exec, st);
    blocking(move || {
        let mut repos = Vec::new();
        let mut bases = BTreeMap::new();
        for place in &run.places {
            let mark = marks.iter().find(|mark| mark.repo == place.repo);
            let (base, git_ref) = marks::review_base(place, mark).map_err(unread)?;
            if base == Base::LastReview {
                bases.insert(place.repo.clone(), git_ref);
            }
            repos.push(RepoSince {
                repo: place.repo.clone(),
                base,
            });
        }
        let diff = match run.diff(|place| bases.get(&place.repo).cloned().flatten()) {
            // Its task is closed: the comments can still be read.
            Err(e) if e.code == "diff_gone" || e.code == "code_lost" => String::new(),
            other => other?,
        };
        Ok((repos, diff))
    })
    .await
}

/// Why the code of a run is not read. That it is lost is said as such.
fn unread(error: WorkspaceError) -> ApiError {
    EngineError::from(error).into()
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(ApiError::internal)?
}
