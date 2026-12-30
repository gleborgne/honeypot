//! The review of a work by another agent (spec §8, "A review by an agent"): the human asks for it,
//! with a click or at the launch, and decides what becomes of each remark. Nothing is sent to an
//! agent without them, and a review never starts another one.
//!
//! The run of the reviewer is not one of the runs of the task: the journal of the task follows it
//! with its own events, and nothing it does counts as work.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use honeypot_core::agent_review::{
    AgentReview, MAX_INSTRUCTIONS, MAX_READERS, ReviewCost, ReviewScope,
};
use honeypot_core::event::{AgentReviewChange, AgentReviewEvent};
use honeypot_core::projection::TaskRecord;
use honeypot_core::roles::{RoleFallback, RoleModel, TeamRole, recommended};
use honeypot_core::{ExecutionEvent, ExecutionId, HarnessKind, ProjectId, TaskEvent, TaskId};
use honeypot_store::MachineSettings;
use serde::{Deserialize, Serialize};

use super::tasks::{TaskPath, unknown_task};
use super::{ApiJson, project_id};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

mod choice;
mod end;
mod follow;
mod launch;
mod prompt;
mod remarks;
mod target;

pub(super) use remarks::work_in;
use target::{Target, files_in};

pub(crate) use end::settle_all;
pub(super) use end::stop_running;
pub(crate) use follow::start_asked;

pub fn task_routes() -> Router<AppState> {
    Router::new()
        .route("/agent-review", get(offer).post(start).delete(stop))
        .route("/agent-review/remarks", post(remarks::decide))
        .route("/agent-review/cost", get(cost))
}

pub fn project_routes() -> Router<AppState> {
    Router::new().route("/projects/{project}/agent-review", get(at_launch))
}

/// Writes one step of a review in the journal of the task.
fn journal(
    core: &Core,
    task: &TaskId,
    execution: &ExecutionId,
    change: AgentReviewChange,
) -> ApiResult<()> {
    let event = AgentReviewEvent {
        execution: execution.clone(),
        change,
    };
    core.append_task(task, TaskEvent::AgentReview(event))?;
    Ok(())
}

/// The human asked at the launch of `run` for a review of what it does.
pub(super) fn ask(core: &Arc<Core>, task: &TaskId, run: &ExecutionId) {
    if let Err(e) = journal(core, task, run, AgentReviewChange::Asked) {
        tracing::error!(%task, error = %e.message, "the review asked at the launch is lost");
        return;
    }
    // The run may already have ended.
    follow::spawn(core, task.clone(), None);
}

/// Something happened in a run. `true`: it is a review, not a work of the task.
pub(super) fn on_execution_event(
    core: &Arc<Core>,
    execution: &ExecutionId,
    event: &ExecutionEvent,
) -> bool {
    let Some(exec) = core.exec_ref(execution) else {
        return false;
    };
    let is_review = exec.reviews;
    if follow::moves(event) {
        follow::spawn(core, exec.task, is_review.then(|| execution.clone()));
    }
    is_review
}

// ---------------------------------------------------------------------------
// What the human is told before
// ---------------------------------------------------------------------------

/// How many files there are to read.
#[derive(Debug, Default, Serialize)]
struct Files {
    all: usize,
    /// `null`: what the last batch changed is not known, or nothing.
    last_batch: Option<usize>,
}

#[derive(Debug, Serialize)]
struct OfferedModel {
    #[serde(flatten)]
    model: RoleModel,
    /// HoneyPot recommends it for a review.
    recommended: bool,
    cost: Option<ReviewCost>,
}

/// Who would review, and what is known of the price.
#[derive(Debug, Serialize)]
struct Who {
    /// `null`: no account can review now.
    reviewer: Option<RoleModel>,
    fallback: Option<RoleFallback>,
    cost: Option<ReviewCost>,
}

impl Who {
    fn of(core: &Core, project: &ProjectId, worked_on: Option<HarnessKind>) -> Self {
        let found = choice::reviewer(core, project, worked_on, None).ok();
        Self {
            cost: found.as_ref().and_then(|r| choice::cost(core, &r.runs_on)),
            fallback: found.as_ref().and_then(|r| r.fallback.clone()),
            reviewer: found.map(|r| r.runs_on),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Offer {
    /// Why no review may start now: the code the start would answer.
    refused: Option<&'static str>,
    /// The run whose work would be read.
    reviewed: Option<ExecutionId>,
    files: Files,
    #[serde(flatten)]
    who: Who,
    /// What the agents already set can review with.
    models: Vec<OfferedModel>,
}

fn offer_of(core: &Core, task: &TaskId, record: &TaskRecord) -> Offer {
    let mut refused = target::ready(core, record).err().map(|e| e.code);
    // While a reviewer reads too: the screen says how many files.
    let target = Target::of(core, record);
    let mut files = Files::default();
    if let Some(target) = &target {
        let count = |scope| {
            let patch = target.patch(core, task, scope);
            patch.map(|p: String| files_in(&p))
        };
        let (all, last_batch) = std::thread::scope(|scope| {
            let last_batch = scope.spawn(|| count(ReviewScope::LastBatch));
            (count(ReviewScope::All), last_batch.join())
        });
        match all {
            Ok(all) => files.all = all,
            Err(e) => refused = refused.or(Some(e.code)),
        }
        files.last_batch = last_batch.ok().and_then(Result::ok);
    }
    let project = target.as_ref().map(|t| t.exec.project.clone());
    let project = project.as_ref().or(record.main_project());
    let who = match project {
        Some(project) => Who::of(core, project, target.as_ref().and_then(Target::harness)),
        None => Who {
            reviewer: None,
            fallback: None,
            cost: None,
        },
    };
    if who.reviewer.is_none() {
        refused = refused.or(Some("no_reviewer"));
    }
    let models = choice::offered(core, project)
        .into_iter()
        .map(|model| OfferedModel {
            recommended: recommended(TeamRole::Reviewer, model.harness)
                .is_some_and(|name| model.model.as_deref() == Some(name)),
            cost: choice::cost(core, &model),
            model,
        });
    Offer {
        refused,
        reviewed: target.map(|t| t.run),
        files,
        who,
        models: models.collect(),
    }
}

/// `GET …/agent-review`: what a review started now would read, with whom, at what price.
async fn offer(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<Offer>> {
    let core = Arc::clone(&state.core);
    // Git counts the files.
    let offer = tokio::task::spawn_blocking(move || {
        let board = path.board(&core)?;
        ApiResult::Ok(offer_of(&core, &path.task, path.find(&board)?))
    });
    offer.await.map_err(ApiError::internal)?.map(Json)
}

#[derive(Deserialize)]
struct CostQuery {
    /// Absent: who would review.
    harness: Option<HarnessKind>,
    model: Option<String>,
}

/// `GET …/agent-review/cost`: the range of the reviews already done with this model, `null` when
/// fewer than three are known.
async fn cost(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    Query(query): Query<CostQuery>,
) -> ApiResult<Json<Option<ReviewCost>>> {
    let core = Arc::clone(&state.core);
    let cost = tokio::task::spawn_blocking(move || {
        let board = path.board(&core)?;
        let record = path.find(&board)?;
        if let Some(harness) = query.harness {
            let on = RoleModel {
                harness,
                model: query.model,
                effort: None,
            };
            return Ok(choice::cost(&core, &on));
        }
        let target = Target::of(&core, record);
        let project = target.as_ref().map(|t| &t.exec.project);
        let Some(project) = project.or(record.main_project()) else {
            return Ok(None);
        };
        let harness = target.as_ref().and_then(Target::harness);
        ApiResult::Ok(Who::of(&core, project, harness).cost)
    });
    cost.await.map_err(ApiError::internal)?.map(Json)
}

/// The option of the launch window.
#[derive(Debug, Serialize)]
pub struct AtLaunch {
    /// The last answer of the human for this project.
    on: bool,
    #[serde(flatten)]
    who: Who,
}

/// `GET /projects/{p}/agent-review`.
async fn at_launch(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<AtLaunch>> {
    let core = Arc::clone(&state.core);
    let project = project_id(project);
    core.project(&project)?;
    let view = tokio::task::spawn_blocking(move || {
        let settings = MachineSettings::load(&core.layout).map_err(ApiError::internal)?;
        ApiResult::Ok(AtLaunch {
            on: settings.agent_review.contains(&project),
            who: Who::of(&core, &project, None),
        })
    });
    view.await.map_err(ApiError::internal)?.map(Json)
}

// ---------------------------------------------------------------------------
// Start and stop
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
struct StartReview {
    /// Absent: the one of the role. From an older app, which knows one reviewer only.
    #[serde(default)]
    model: Option<RoleModel>,
    /// Those that read together. Empty: `model`.
    #[serde(default)]
    readers: Vec<RoleModel>,
    /// What to look at, in the words of the human.
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default)]
    scope: ReviewScope,
}

impl StartReview {
    fn wanted(self) -> ApiResult<launch::Wanted> {
        let mut readers: Vec<RoleModel> = Vec::new();
        for model in match self.readers.is_empty() {
            true => self.model.into_iter().collect(),
            false => self.readers,
        } {
            // The same agent twice reads the same thing twice.
            if !readers.contains(&model) {
                readers.push(model);
            }
        }
        if readers.len() > MAX_READERS {
            return Err(ApiError::invalid(
                "too_many_reviewers",
                format!("{MAX_READERS} reviewers at most"),
            )
            .with("max", MAX_READERS.to_string()));
        }
        let instructions = self.instructions.map(|text| text.trim().to_owned());
        let instructions = instructions.filter(|text| !text.is_empty());
        if (instructions.as_ref()).is_some_and(|t| t.chars().count() > MAX_INSTRUCTIONS) {
            return Err(ApiError::invalid(
                "review_instructions_too_long",
                format!("{MAX_INSTRUCTIONS} characters at most"),
            )
            .with("max", MAX_INSTRUCTIONS.to_string()));
        }
        Ok(launch::Wanted {
            readers,
            scope: self.scope,
            instructions,
        })
    }
}

/// The review of the task as it is now.
fn current(core: &Core, task: &TaskId) -> ApiResult<AgentReview> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    record
        .agent_review
        .clone()
        .ok_or_else(|| ApiError::not_found("no_review", "no agent reviewed this task"))
}

/// `POST …/agent-review`.
async fn start(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<StartReview>,
) -> ApiResult<(StatusCode, Json<AgentReview>)> {
    let core = Arc::clone(&state.core);
    path.find(&*path.board(&core)?)?;
    let task = path.task;
    // To its end, even when whoever asked hangs up: nobody would know the run.
    let started = tokio::spawn(async move {
        launch::start_now(&core, &task, body.wanted()?).await?;
        current(&core, &task)
    });
    let review = started.await.map_err(ApiError::internal)??;
    Ok((StatusCode::CREATED, Json(review)))
}

/// `asked`: the review the screen of the human shows, absent from an older app. Another one took
/// its place: they decide of nothing they did not see.
fn check_shown(review: &AgentReview, asked: Option<&ExecutionId>) -> ApiResult<()> {
    if asked.is_some_and(|run| *run != review.execution) {
        return Err(ApiError::conflict(
            "review_changed",
            "another review took the place of this one",
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
struct StopQuery {
    #[serde(default)]
    review: Option<ExecutionId>,
}

/// `DELETE …/agent-review`.
async fn stop(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    Query(query): Query<StopQuery>,
) -> ApiResult<Json<AgentReview>> {
    let core = Arc::clone(&state.core);
    path.find(&*path.board(&core)?)?;
    let task = path.task;
    let stopped = tokio::spawn(async move {
        let runtime = core.task(&task)?;
        let _gate = runtime.gate.lock().await;
        if !end::running(&core, &task).is_empty() {
            check_shown(&current(&core, &task)?, query.review.as_ref())?;
        }
        if !stop_running(&core, &task).await? {
            return Err(ApiError::conflict(
                "no_review_running",
                "no agent reviews this task now",
            ));
        }
        current(&core, &task)
    });
    stopped.await.map_err(ApiError::internal)?.map(Json)
}
