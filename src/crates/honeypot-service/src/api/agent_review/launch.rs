//! The start of a review: its changes are read first, then it starts with the gate of the task.

use std::sync::Arc;

use honeypot_config::ResolvedOrchestration;
use honeypot_config::review_run::{REVIEW_RUN, review_run};
use honeypot_core::agent_review::{ReviewFailure, ReviewScope};
use honeypot_core::event::{AgentReviewChange, ReviewStarted};
use honeypot_core::roles::{FallbackReason, RoleModel};
use honeypot_core::{ExecutionId, TaskId};
use honeypot_engine::ReviewRequest;

use super::choice::{self, Refused, Reviewer};
use super::target::{self, Target};
use super::{end, journal, prompt};
use crate::api::runs::task_spec;
use crate::api::tasks::unknown_task;
use crate::core::{Core, ExecRef};
use crate::error::{ApiError, ApiResult};

/// What the human asks for.
pub(super) struct Wanted {
    /// Empty: the one of the role.
    pub readers: Vec<RoleModel>,
    pub scope: ReviewScope,
    pub instructions: Option<String>,
}

/// What a review needs, read before anything is written.
struct Ready {
    target: Target,
    patch: String,
    scope: ReviewScope,
    instructions: Option<String>,
    automatic: bool,
}

impl Ready {
    /// The changes were read without the gate of the task, which Git could hold for as long as it
    /// wants. The caller holds it now: whether they are still those of the work that waits.
    fn check(&self, core: &Core, task: &TaskId) -> ApiResult<()> {
        let board = core.board();
        let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
        let now = target::ready(core, record)?;
        if now.run != self.target.run || now.request() != self.target.request() {
            return Err(ApiError::conflict(
                "agent_working",
                "the work moved while its changes were read",
            ));
        }
        Ok(())
    }
}

/// The human asks for it now. Takes the gate of the task.
pub(super) async fn start_now(core: &Arc<Core>, task: &TaskId, wanted: Wanted) -> ApiResult<()> {
    let (at, of) = (Arc::clone(core), task.clone());
    // Git writes the patch.
    let read = tokio::task::spawn_blocking(move || {
        let core = &at;
        for model in &wanted.readers {
            choice::asked(core, model)?;
        }
        let board = core.board();
        let record = board.tasks.get(&of).ok_or_else(|| unknown_task(&of))?;
        let target = target::ready(core, record)?;
        let patch = target.patch(core, &of, wanted.scope)?;
        let (project, on) = (&target.exec.project, target.harness());
        let reviewers = match wanted.readers.is_empty() {
            true => vec![choice::reviewer(core, project, on, None)?],
            false => (wanted.readers.iter())
                .map(|model| choice::reviewer(core, project, on, Some(model)))
                .collect::<Result<_, _>>()?,
        };
        let ready = Ready {
            target,
            patch,
            scope: wanted.scope,
            instructions: wanted.instructions,
            automatic: false,
        };
        ApiResult::Ok((ready, reviewers))
    });
    let (ready, reviewers) = read.await.map_err(ApiError::internal)??;
    let runtime = core.task(task)?;
    let _gate = runtime.gate.lock().await;
    ready.check(core, task)?;
    start(core, task, ready, reviewers).await?;
    if runtime.read(|state| state.record.as_ref().is_some_and(|r| r.is_closed())) {
        core.append_task(task, honeypot_core::TaskEvent::TaskReopened)?;
    }
    Ok(())
}

/// The one the human asked for when they launched `run`. Nothing to read yet: it still waits.
/// Takes the gate of the task.
pub(super) async fn start_asked(
    core: &Arc<Core>,
    task: &TaskId,
    run: &ExecutionId,
) -> ApiResult<()> {
    let (at, of, run) = (Arc::clone(core), task.clone(), run.clone());
    let read = tokio::task::spawn_blocking(move || {
        let core = &at;
        let board = core.board();
        let record = board.tasks.get(&of)?;
        target::ready(core, record).ok()?;
        let target = Target::this(core, &run)?;
        let scope = ReviewScope::All;
        let patch = target.patch(core, &of, scope).ok()?;
        let reviewer = choice::reviewer(core, &target.exec.project, target.harness(), None);
        let ready = Ready {
            target,
            patch,
            scope,
            instructions: None,
            automatic: true,
        };
        Some((ready, reviewer))
    });
    let Some((ready, reviewer)) = read.await.map_err(ApiError::internal)? else {
        return Ok(());
    };
    let runtime = core.task(task)?;
    let _gate = runtime.gate.lock().await;
    let board = core.board();
    let asked = board
        .tasks
        .get(task)
        .filter(|r| !r.is_closed())
        .and_then(|r| r.agent_review_asked.as_ref());
    // What moved the work or started the review meanwhile brings its own look.
    if core.is_stopping() || asked != Some(&ready.target.run) || ready.check(core, task).is_err() {
        return Ok(());
    }
    match reviewer {
        Ok(reviewer) => start(core, task, ready, vec![reviewer]).await,
        Err(refused) => {
            // They were promised a review: they are told why there is none.
            let Refused { wanted, reason } = refused;
            let id = ExecutionId::new();
            let started = started(&ready, wanted, None, None);
            journal(core, task, &id, started)?;
            let reason = match reason {
                FallbackReason::NoAccount | FallbackReason::ToolLimits => ReviewFailure::SignedOut,
                FallbackReason::NoQuota => ReviewFailure::OutOfQuota,
            };
            journal(core, task, &id, AgentReviewChange::Failed { reason })
        }
    }
}

fn started(
    ready: &Ready,
    agent: RoleModel,
    fallback: Option<honeypot_core::roles::RoleFallback>,
    beside: Option<ExecutionId>,
) -> AgentReviewChange {
    AgentReviewChange::Started(Box::new(ReviewStarted {
        project: ready.target.exec.project.clone(),
        reviewed: ready.target.run.clone(),
        request: ready.target.request(),
        scope: ready.scope,
        agent,
        fallback,
        automatic: ready.automatic,
        beside,
        instructions: ready.instructions.clone(),
    }))
}

/// Starts every reviewer. All of them are in the journal before the first one works: the review
/// is over when nobody reads any more.
async fn start(
    core: &Arc<Core>,
    task: &TaskId,
    ready: Ready,
    reviewers: Vec<Reviewer>,
) -> ApiResult<()> {
    let mut requests = Vec::new();
    for reviewer in reviewers {
        let id = ExecutionId::new();
        let request = request(core, task, &ready, &id, reviewer.agent)?;
        requests.push((id, request, reviewer.runs_on, reviewer.fallback));
    }
    let mut runs = Vec::new();
    let mut first = None;
    for (id, request, runs_on, fallback) in requests {
        let exec = ExecRef {
            orchestration: REVIEW_RUN.to_owned(),
            reviews: true,
            ..ready.target.exec.clone()
        };
        // First, so that no event of the run is taken for work, and that a stop in between is
        // seen.
        core.register_execution(id.clone(), exec);
        let started = started(&ready, runs_on, fallback, first.clone());
        journal(core, task, &id, started)?;
        first.get_or_insert_with(|| id.clone());
        runs.push((id, request));
    }
    let (count, mut errors) = (runs.len(), Vec::new());
    for (id, request) in runs {
        errors.extend(run(core, task, id, request).await?);
    }
    // One that works is a review. The one of the launch has no one to answer to: the task says it.
    match errors.pop() {
        Some(error) if errors.len() + 1 == count && !ready.automatic => Err(error),
        _ => Ok(()),
    }
}

/// Starts one reviewer. `Some`: why it could not, already in the journal.
async fn run(
    core: &Arc<Core>,
    task: &TaskId,
    id: ExecutionId,
    request: ReviewRequest,
) -> ApiResult<Option<ApiError>> {
    let engine = core.engine.clone();
    let handle = tokio::task::spawn_blocking(move || engine.start_review(request)).await;
    let error = match handle.map_err(ApiError::internal) {
        Ok(Ok(handle)) => {
            let (core, task) = (Arc::clone(core), task.clone());
            tokio::spawn(async move {
                let outcome = handle.wait().await;
                tracing::info!(execution = %id, status = ?outcome.status, "review ended");
                end::look(&core, &task, &id).await;
            });
            return Ok(None);
        }
        Ok(Err(e)) => ApiError::invalid("start_failed", e.to_string()),
        Err(e) => e,
    };
    let message = error.message.clone();
    let reason = ReviewFailure::Error { message };
    journal(core, task, &id, AgentReviewChange::Failed { reason })?;
    Ok(Some(error))
}

fn request(
    core: &Core,
    task: &TaskId,
    ready: &Ready,
    id: &ExecutionId,
    agent: honeypot_config::resolve::ResolvedAgent,
) -> ApiResult<ReviewRequest> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    let mut spec = task_spec(task, record, None);
    spec.description = prompt::description(
        record,
        ready.scope,
        ready.instructions.as_deref(),
        &ready.patch,
    );
    let state = &ready.target.state;
    // The repositories of the run it reads, whatever the files of the project say now.
    let reviewed: ResolvedOrchestration =
        serde_json::from_value(state.resolved_config.clone()).map_err(ApiError::internal)?;
    let workspace = state.workspace.clone();
    Ok(ReviewRequest {
        id: id.clone(),
        task: spec,
        resolved: review_run(reviewed.project, agent),
        folder: core.task(task)?.folder.clone(),
        workspace: workspace.ok_or_else(|| {
            ApiError::conflict("nothing_to_review", "no run of this task has any code")
        })?,
    })
}
