//! The team HoneyPot offers for a plan. It is offered while nobody works, once for each version
//! of the plan, and starts only when the human says so.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_config::ResolvedOrchestration;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::answered::DeviceRef;
use honeypot_core::projection::{ExecutionState, PendingKind, TaskRecord};
use honeypot_core::team_plan::{TeamPart, team_of};
use honeypot_core::team_view::{ProposedPart, TeamProposal};
use honeypot_core::{
    DocumentKind, ExecutionId, ExecutionStatus, HumanAnswer, HumanRequestKind, ProjectId,
    RequestId, RunsOn, TaskEvent, TaskId,
};
use serde::{Deserialize, Serialize};

use super::recipe::{self, Models, Plan, team_agent};
use crate::AppState;
use crate::api::executions::{StartBody, launch};
use crate::api::review::Words;
use crate::api::review::decision;
use crate::api::runs::is_last_step;
use crate::api::{ApiJson, is_active, task_id, unknown_task};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// Most agents offered at once, whatever the project allows.
const MAX_PARTS: usize = 6;

/// A team that can start now.
struct Offer {
    document: String,
    version: u32,
    title: String,
    parts: Vec<TeamPart>,
    project: ProjectId,
    /// The profile of the supervisor and of its agents.
    agent: ResolvedAgent,
    planning: Option<Planning>,
}

/// The run that wrote the plan, when it waits for the human to read it.
struct Planning {
    run: ExecutionId,
    request: RequestId,
    /// Nothing is left to run after this review.
    last: bool,
}

impl Planning {
    fn of(run: &ExecutionId, state: &ExecutionState) -> Option<Self> {
        let mut pending = state.pending.iter();
        let (request, gate) = pending.next()?;
        let review = matches!(
            gate.kind,
            PendingKind::Human {
                kind: HumanRequestKind::Review,
                ..
            }
        );
        // Something else waits too, or an agent works again on what there is to read.
        if !review || pending.next().is_some() || state.is_held(gate) {
            return None;
        }
        Some(Self {
            run: run.clone(),
            request: request.clone(),
            last: is_last_step(state, &gate.step),
        })
    }
}

/// How many agents HoneyPot offers for the plan of a task: "start 3 agents?".
pub(in crate::api) fn offered(core: &Core, task: &TaskId, record: &TaskRecord) -> Option<u32> {
    let offer = offer(core, task, record)?;
    u32::try_from(offer.parts.len()).ok()
}

fn offer(core: &Core, task: &TaskId, record: &TaskRecord) -> Option<Offer> {
    if record.is_closed() {
        return None;
    }
    let (document, plan) = core.task(task).ok()?.read(|state| {
        let plans = state.documents.iter();
        let (name, plan) = plans
            .filter(|(_, d)| d.kind == DocumentKind::Plan)
            .max_by_key(|(_, d)| d.updated_at)?;
        let answer = state.team_answers.get(name);
        let answered = answer.is_some_and(|a| a.version == plan.version);
        (!answered).then(|| (name.clone(), plan.clone()))
    })?;
    // Out of the lock of the task: a large plan takes a while to cut.
    let by = [plan.updated_by.agent(), plan.author.agent()];
    let by = by.into_iter().flatten().next();
    // The run of the agent that wrote the plan, or one that started it.
    let wrote = |run: &ExecutionId| {
        let mut below = record.runs_below(run).into_iter();
        by.is_some_and(|by| by.execution == *run || below.any(|e| e.execution == by.execution))
    };
    let mut planning = None;
    for run in &record.executions {
        match core.exec_status(&run.execution) {
            Some(ExecutionStatus::WaitingReview) if planning.is_none() && wrote(&run.execution) => {
                let gate = core.read_exec(&run.execution, |s| Planning::of(&run.execution, s));
                planning = Some(gate.flatten()?);
            }
            // The review of another run is about something else: it comes first.
            Some(status) if is_active(status) => return None,
            _ => {}
        }
    }
    let written = by.and_then(|by| core.exec_ref(&by.execution));
    let project = written
        .map(|run| run.project)
        .filter(|p| record.projects.contains(p))
        .or_else(|| record.main_project().cloned())?;
    let catalog = core.catalog();
    let limit = catalog.projects.get(project.as_str())?;
    let limit = limit.config.value.max_agents.map_or(MAX_PARTS, |max| {
        usize::try_from(max).unwrap_or(MAX_PARTS).min(MAX_PARTS)
    });
    let parts = team_of(&plan, limit)?;
    // The author of the plan, unless it only reads; then who works with it.
    let writable = |name: &str| {
        honeypot_config::resolve_agent(&catalog, project.as_str(), name)
            .ok()
            .flatten()
            .filter(recipe::can_write)
    };
    let author = by.and_then(|by| {
        core.read_exec(&by.execution, |state| {
            state.agents.get(&by.agent).map(|a| a.name.clone())
        })
        .flatten()
    });
    let agent = author
        .as_deref()
        .and_then(writable)
        .or_else(|| {
            // Only inspect the recipe when the author cannot take the job.
            let config = core.read_exec(&by?.execution, |state| state.resolved_config.clone())?;
            recipe::agents_of(&config)
                .iter()
                .find_map(|other| writable(&other.name))
        })
        .or_else(|| {
            catalog
                .agents_for(Some(project.as_str()))
                .keys()
                .find_map(|name| writable(name))
        })?;
    Some(Offer {
        document,
        version: plan.version,
        title: plan.title.clone(),
        parts,
        project,
        agent,
        planning,
    })
}

impl Offer {
    fn view(self, core: &Core) -> TeamProposal {
        let models = Models::of(core, &self.agent);
        TeamProposal {
            supervisor: team_agent(&self.agent, &models.supervisor),
            parts: (self.parts.iter())
                .map(|part| ProposedPart {
                    part: part.clone(),
                    agent: team_agent(&self.agent, &models.part),
                })
                .collect(),
            document: self.document,
            version: self.version,
            request: self.planning.map(|gate| gate.request),
            title: self.title,
            fallbacks: models.fallbacks,
            // Nothing says yet what a team used.
            cost: None,
        }
    }
}

/// `GET /tasks/{t}/team-proposal`: `null` when there is nothing to offer.
pub async fn get(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Option<TeamProposal>>> {
    let task = task_id(task);
    let board = state.core.board();
    let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
    let core = &state.core;
    Ok(Json(offer(core, &task, record).map(|o| o.view(core))))
}

#[derive(Deserialize)]
pub struct AnswerBody {
    /// Several agents; `false`: one agent carries out the whole plan.
    start: bool,
    /// What the human changed. A part left out keeps what was proposed.
    #[serde(default)]
    parts: Vec<Pick>,
    /// The plan they had before them, and its version: one that changed since is offered again.
    #[serde(default)]
    document: Option<String>,
    #[serde(default)]
    version: Option<u32>,
    /// `revision` of the review of the plan they had before them. A phone always sends it.
    #[serde(default)]
    seen: Option<String>,
    #[serde(default)]
    device: Option<DeviceRef>,
}

#[derive(Deserialize)]
struct Pick {
    id: String,
    /// `null`: the one that was proposed.
    #[serde(default)]
    model: Option<String>,
}

#[derive(Serialize)]
pub struct Started {
    /// The run that carries out the plan.
    execution: ExecutionId,
}

/// `POST /tasks/{t}/team-proposal`.
pub async fn answer(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<AnswerBody>,
) -> ApiResult<(StatusCode, Json<Started>)> {
    let (core, task) = (Arc::clone(&state.core), task_id(task));
    // To its end, even when whoever asked hangs up.
    let started = tokio::spawn(async move { begin(&core, task, body).await });
    let execution = started.await.map_err(ApiError::internal)??;
    Ok((StatusCode::CREATED, Json(Started { execution })))
}

async fn begin(core: &Arc<Core>, task: TaskId, body: AnswerBody) -> ApiResult<ExecutionId> {
    let AnswerBody {
        start,
        parts,
        document,
        version,
        seen,
        device,
    } = body;
    let (offer, review) = {
        let board = core.board();
        let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
        let offer = offer(core, &task, record).ok_or_else(nothing_offered)?;
        // Asked when the plan was launched: it is about the work, which starts now.
        let asked = record.agent_review_asked.as_ref();
        let review =
            asked.is_some_and(|run| offer.planning.as_ref().is_some_and(|p| p.run == *run));
        (offer, review)
    };
    if version.is_some_and(|seen| seen != offer.version)
        || document.is_some_and(|seen| seen != offer.document)
    {
        return Err(plan_changed());
    }
    // Said even when they start nothing with it.
    let models = Models::of(core, &offer.agent);
    let picks = offer.picks(parts, &models.part)?;
    let answer = Answer {
        document: offer.document.clone(),
        version: offer.version,
        team: start.then_some((models.supervisor, picks)),
    };
    // Its review is approved, now or once the team works: what would refuse it is said before.
    if let Some(gate) = (offer.planning.as_ref()).filter(|gate| gate.last || !start) {
        let (core, task, run) = (Arc::clone(core), task.clone(), gate.run.clone());
        let (seen, from_device) = (seen.clone(), device.is_some());
        tokio::task::spawn_blocking(move || {
            decision::check_plain(&core, &task, &run, seen.as_deref(), from_device)
        })
        .await
        .map_err(ApiError::internal)??;
    }
    // The recipe of the plan goes on: its next step carries the plan out.
    if let Some(gate) = offer.planning.as_ref().filter(|gate| !start && !gate.last) {
        settle(core, gate, true, seen, device).await?;
        answer.note(core, &task);
        return Ok(gate.run.clone());
    }
    let recipe = format!("agent:{}", offer.agent.name);
    let mut run = StartBody::new(recipe, None, None, None, Vec::new(), Vec::new(), review);
    run.team = Some(answer);
    let (execution, ..) = launch(Arc::clone(core), offer.project, task.clone(), run).await?;
    if let Some(gate) = &offer.planning {
        // The team works already: what waits for the human beside it only confuses them.
        if let Err(e) = settle(core, gate, gate.last, seen, device).await {
            tracing::warn!(task = %task, error = %e.message, "cannot end the run that wrote the plan");
        }
    }
    Ok(execution)
}

/// The human read the plan: its run ends well, as from its own review, or stops there when it
/// would go on beside the team.
async fn settle(
    core: &Arc<Core>,
    gate: &Planning,
    approve: bool,
    seen: Option<String>,
    device: Option<DeviceRef>,
) -> ApiResult<()> {
    if !approve {
        return Ok(core.engine.cancel(&gate.run).await?);
    }
    let core = Arc::clone(core);
    let (run, request) = (gate.run.clone(), gate.request.clone());
    let approved = tokio::task::spawn_blocking(move || {
        let approve = HumanAnswer::Approve { comment: None };
        decision::answer(&core, &run, &request, approve, Words::about(seen), device)
    });
    approved.await.map_err(ApiError::internal)??;
    Ok(())
}

fn nothing_offered() -> ApiError {
    ApiError::conflict(
        "no_team_proposal",
        "no team is offered for this task now: somebody works, or the plan was answered",
    )
}

fn plan_changed() -> ApiError {
    ApiError::conflict(
        "team_plan_changed",
        "the plan changed since it was shown: look at the parts again",
    )
}

impl Offer {
    /// What each part runs on, with what the human changed.
    fn picks(&self, asked: Vec<Pick>, usual: &RunsOn) -> ApiResult<Vec<RunsOn>> {
        for pick in &asked {
            if !self.parts.iter().any(|part| part.id == pick.id) {
                return Err(ApiError::invalid(
                    "unknown_part",
                    format!("no part {:?} in this team", pick.id),
                ));
            }
            if let Some(model) = &pick.model
                && !honeypot_engine::is_model_name(model)
            {
                return Err(ApiError::invalid(
                    "invalid_model",
                    format!("{model:?} is not the name of a model"),
                ));
            }
        }
        let of_part = |part: &TeamPart| {
            let mut runs_on = usual.clone();
            let pick = asked.iter().find(|pick| pick.id == part.id);
            if let Some(model) = pick.and_then(|pick| pick.model.clone()) {
                runs_on.model = Some(model);
            }
            runs_on
        };
        Ok(self.parts.iter().map(of_part).collect())
    }
}

/// What the human answered, on its way to the run that starts with it.
pub(in crate::api) struct Answer {
    document: String,
    version: u32,
    /// What the supervisor and each part run on; `None`: a single agent.
    team: Option<(RunsOn, Vec<RunsOn>)>,
}

impl Answer {
    /// Makes the recipe the one of the team, or tells its only agent about the plan. The caller
    /// holds the gate of the task: the offer is looked at again.
    pub(in crate::api) fn apply(
        &self,
        core: &Core,
        (task, record): (&TaskId, &TaskRecord),
        resolved: &mut ResolvedOrchestration,
        description: &mut String,
    ) -> ApiResult<()> {
        let offer = offer(core, task, record).ok_or_else(nothing_offered)?;
        if offer.document != self.document || offer.version != self.version {
            return Err(plan_changed());
        }
        let plan = Plan {
            document: &offer.document,
            title: &offer.title,
        };
        let Some((leads, picks)) = &self.team else {
            description.push_str(&recipe::single(&plan));
            return Ok(());
        };
        if picks.len() != offer.parts.len()
            || !recipe::into_team(resolved, &plan, &offer.parts, leads, picks.clone())
        {
            return Err(plan_changed());
        }
        Ok(())
    }

    /// The offer never returns for this version of the plan.
    pub(in crate::api) fn note(&self, core: &Core, task: &TaskId) {
        let event = TaskEvent::TeamAnswered {
            document: self.document.clone(),
            version: self.version,
            start: self.team.is_some(),
        };
        if let Err(e) = core.append_task(task, event) {
            tracing::error!(task = %task, error = %e.message, "cannot journal the answer to a team");
        }
    }
}
