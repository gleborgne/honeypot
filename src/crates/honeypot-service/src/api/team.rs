//! The team of a task: the one HoneyPot offers for a plan, the agents at work since the start of
//! the run, one that failed and what the human chooses, and two versions of a file.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use honeypot_core::answered::DeviceRef;
use honeypot_core::projection::ExecutionState;
use honeypot_core::team_view::{TeamAgent, TeamView, choices, leader};
use honeypot_core::{
    AgentRef, ExecutionEvent, ExecutionId, HumanAnswer, RequestId, TaskId, TeamChoice, TeamEvent,
};
use honeypot_engine::ReviewWords;
use honeypot_i18n::translate;
use serde::Deserialize;

use super::{ApiJson, ApiQuery, answered, documents, task_id, unknown_task};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

mod proposal;
mod recipe;
mod versions;

pub(super) use proposal::{Answer, offered};

/// Stands for the agent that leads, whatever its running id.
const SUPERVISOR: &str = "supervisor";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/tasks/{task}/team-proposal",
            get(proposal::get).post(proposal::answer),
        )
        .route("/tasks/{task}/team", get(read))
        .route(
            "/tasks/{task}/team/versions",
            get(versions::read).post(versions::choose),
        )
        .route(
            "/tasks/{task}/team/supervisor/restart",
            post(restart_supervisor),
        )
        .route("/tasks/{task}/team/{agent}", post(decide))
}

#[derive(Deserialize)]
pub struct TeamQuery {
    /// A run of the task; absent: the last one with several agents.
    #[serde(default)]
    execution: Option<ExecutionId>,
}

/// `GET /tasks/{t}/team`: `null` while no run had several agents.
async fn read(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiQuery(query): ApiQuery<TeamQuery>,
) -> ApiResult<Json<Option<TeamView>>> {
    let (core, task) = (Arc::clone(&state.core), task_id(task));
    let view = super::thread::journal_read(move || {
        let Some(run) = run_of(&core, &task, query.execution)? else {
            return Ok(None);
        };
        view_of(&core, &task, &run)
    });
    Ok(Json(view.await?))
}

/// The run the human looks at: the one they name, else the last one with several agents.
fn run_of(
    core: &Core,
    task: &TaskId,
    asked: Option<ExecutionId>,
) -> ApiResult<Option<ExecutionId>> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    if let Some(run) = asked {
        return match record.execution(&run) {
            Some(_) => Ok(Some(run)),
            None => Err(ApiError::not_found(
                "unknown_execution",
                format!("no execution {run} in this task"),
            )),
        };
    }
    let several = |run: &ExecutionId| core.read_exec(run, |s| s.agents.len() > 1) == Some(true);
    let mut runs = record.executions.iter().rev().map(|e| &e.execution);
    Ok(runs.find(|run| several(run)).cloned())
}

fn view_of(core: &Core, task: &TaskId, run: &ExecutionId) -> ApiResult<Option<TeamView>> {
    let (exec, state) = super::executions::lookup(core, run)?;
    if state.agents.len() < 2 {
        return Ok(None);
    }
    // Long journals are never kept whole in memory: the outline is, and reads only what was added.
    let events = (core.transcript).outline(run, &exec.folder.run_events(run))?;
    let documents = core.task(task)?.read(|state| state.documents.clone());
    let frozen = recipe::agents_of(&state.resolved_config);
    let profiles = |name: &str| {
        let agent = frozen.iter().find(|a| a.name == name)?;
        Some(TeamAgent {
            profile: agent.name.clone(),
            harness: Some(agent.harness),
            model: agent.model.clone(),
        })
    };
    let now = core.now();
    Ok(TeamView::of(
        run, &events, &state, &documents, &profiles, now,
    ))
}

#[derive(Deserialize)]
struct ChoiceBody {
    action: TeamChoice,
    #[serde(flatten)]
    asked: Asked,
}

#[derive(Deserialize, Default)]
struct Asked {
    #[serde(default)]
    execution: Option<ExecutionId>,
    /// The `request` of the failure the human had before them: refused once it is another one.
    #[serde(default)]
    request: Option<RequestId>,
    /// The paired phone it comes from.
    #[serde(default)]
    device: Option<DeviceRef>,
}

/// `POST /tasks/{t}/team/{agent}`: what becomes of an agent that failed.
async fn decide(
    State(state): State<AppState>,
    Path((task, agent)): Path<(String, String)>,
    ApiJson(body): ApiJson<ChoiceBody>,
) -> ApiResult<StatusCode> {
    choose(&state.core, &task_id(task), &agent, body.action, body.asked).await
}

/// `POST /tasks/{t}/team/supervisor/restart`.
async fn restart_supervisor(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(asked): ApiJson<Asked>,
) -> ApiResult<StatusCode> {
    let restart = TeamChoice::Restart;
    choose(&state.core, &task_id(task), SUPERVISOR, restart, asked).await
}

async fn choose(
    core: &Arc<Core>,
    task: &TaskId,
    agent: &str,
    choice: TeamChoice,
    asked: Asked,
) -> ApiResult<StatusCode> {
    let runtime = core.task(task)?;
    let _gate = runtime.gate.lock().await;
    let run = run_of(core, task, asked.execution)?.ok_or_else(no_team)?;
    let state = live_state(core, &run)?;
    let agent = match agent {
        SUPERVISOR => leader(&state).ok_or_else(no_team)?,
        agent => agent,
    };
    if !state.agents.contains_key(agent) {
        return Err(ApiError::not_found(
            "unknown_agent",
            format!("no agent {agent} in this run"),
        ));
    }
    let waits = choices(&state, agent).filter(|(request, all)| {
        let shown = asked.request.as_ref().is_none_or(|shown| shown == request);
        shown && all.contains(&choice)
    });
    let Some((request, _)) = waits else {
        return Err(ApiError::conflict(
            "agent_not_down",
            format!("{agent} does not wait for this choice"),
        ));
    };
    let answer = match choice {
        TeamChoice::Restart => HumanAnswer::Retry,
        TeamChoice::LetSupervisor => HumanAnswer::Reply {
            text: String::new(),
        },
        TeamChoice::WithoutIt => HumanAnswer::Skip,
    };
    let words = ReviewWords::default();
    let answered = (core.engine).answer_gate_from(&run, &request, answer, words, asked.device);
    match answered {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(e) => Err(answered::or_answered(core, &request, e.into()).await),
    }
}

fn no_team() -> ApiError {
    ApiError::not_found("no_team", "no run of this task has several agents")
}

fn live_state(core: &Core, run: &ExecutionId) -> ApiResult<ExecutionState> {
    core.engine
        .state(run)
        .ok_or_else(|| ApiError::conflict("not_running", format!("execution {run} is not running")))
}

/// The human goes on without an agent: what it had left leaves the plan, and says why.
pub(crate) fn on_execution_event(
    core: &Arc<Core>,
    execution: &ExecutionId,
    event: &ExecutionEvent,
) {
    if let ExecutionEvent::Team(TeamEvent::Chosen {
        agent,
        choice: TeamChoice::WithoutIt,
    }) = event
        && let Some(exec) = core.exec_ref(execution)
    {
        let gone = AgentRef {
            execution: execution.clone(),
            agent: agent.clone(),
        };
        drop_left_by(core, &exec.task, &gone);
    }
}

/// What a stop, or events lost on the way, left to the agents the human goes on without.
pub(crate) fn settle_teams(core: &Core) {
    let board = core.board();
    let open = board.tasks.iter().filter(|(_, record)| !record.is_closed());
    for (task, _) in open {
        let Ok(runtime) = core.task(task) else {
            continue;
        };
        let in_charge: Vec<AgentRef> = runtime.read(|state| {
            let items = state.documents.values().flat_map(|d| &d.items);
            let left = items.filter(|item| !item.status.is_handled());
            let mut agents: Vec<AgentRef> = Vec::new();
            for agent in left.filter_map(|item| item.agent.as_ref()) {
                if !agents.contains(agent) {
                    agents.push(agent.clone());
                }
            }
            agents
        });
        for agent in &in_charge {
            drop_left_by(core, task, agent);
        }
    }
}

/// Drops the items of an agent the human goes on without. Nothing for any other.
fn drop_left_by(core: &Core, task: &TaskId, agent: &AgentRef) {
    let chosen = core.read_exec(&agent.execution, |state| {
        // The work of the others goes on without the supervisor.
        state.agents.get(&agent.agent)?.parent.as_ref()?;
        let down = state.team.down.get(&agent.agent)?;
        let gone = down.choice == Some(TeamChoice::WithoutIt);
        down.chosen_at.filter(|_| gone)
    });
    let Some(at) = chosen.flatten() else {
        return;
    };
    let note = translate("team.item_left", &[]);
    if let Err(e) = documents::drop_items_of(core, task, agent, at, &note) {
        tracing::warn!(task = %task, error = %e.message, "cannot drop the items of an agent");
    }
}
