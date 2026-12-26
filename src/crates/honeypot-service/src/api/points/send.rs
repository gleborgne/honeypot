//! Points given to an agent at work: a message of their own, in the middle of its turn when its
//! harness allows it. The human sees who gets it before they send.

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::projection::{TaskPoint, TaskRecord, points_for_agent};
use honeypot_core::{AgentRef, PointPromise, PointsTo, TaskId};
use honeypot_engine::EngineError;
use honeypot_engine::messages::new_message_id;
use honeypot_store::TaskLayout;
use serde::{Deserialize, Serialize};

use super::sending::{announce, closed, settle};
use super::{can_leave, chosen, locked};
use crate::AppState;
use crate::api::tasks::{TaskPath, unknown_task};
use crate::api::thread::{reachable, recipient};
use crate::api::{ApiJson, task_id};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum When {
    /// In the middle of its turn, or at once when it waits for a message.
    Now,
    EndOfTurn,
}

#[derive(Debug, Serialize)]
struct Recipient {
    #[serde(flatten)]
    agent: AgentRef,
    /// What the human calls it.
    label: String,
}

/// Who gets the points, and when.
#[derive(Debug, Serialize)]
pub struct PointsRoute {
    to: Recipient,
    when: When,
}

fn route_to(core: &Core, to: AgentRef) -> Option<PointsRoute> {
    let session = core.engine.agent_session(&to.execution, &to.agent)?;
    let label = core.exec_state(&to.execution).and_then(|state| {
        let agent = state.agents.get(&to.agent)?;
        Some(agent.label.clone().unwrap_or_else(|| agent.name.clone()))
    });
    Some(PointsRoute {
        when: match session.busy && session.queues_mid_turn {
            true => When::EndOfTurn,
            false => When::Now,
        },
        to: Recipient {
            label: label.unwrap_or_else(|| to.agent.clone()),
            agent: to,
        },
    })
}

/// `GET /tasks/{t}/points/route`: who would get the points now; `null` when nobody works.
pub async fn route(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Option<PointsRoute>>> {
    let core = &state.core;
    let task = task_id(task);
    let board = core.board();
    let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
    let route = recipient(core, record).and_then(|to| route_to(core, to));
    Ok(Json(route))
}

#[derive(Deserialize)]
pub struct SendBody {
    ids: Vec<u64>,
    /// Absent or `null`: the agent `GET …/points/route` names.
    #[serde(default)]
    to: Option<AgentRef>,
}

/// `POST /tasks/{t}/points/send`.
pub async fn send(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
    ApiJson(body): ApiJson<SendBody>,
) -> ApiResult<Json<PointsRoute>> {
    let sent = locked(&state, path, move |core, task, record| {
        if record.is_closed() {
            return Err(ApiError::conflict("task_closed", "reopen the task first"));
        }
        let points = chosen(core, record, &body.ids)?;
        let to = match body.to {
            Some(to) => (reachable(core, record).iter())
                .any(|(_, agent, _)| *agent == to)
                .then_some(to),
            None => recipient(core, record),
        };
        let route = to
            .and_then(|to| route_to(core, to))
            .ok_or_else(nobody_at_work)?;
        give(core, task, &points, &route.to.agent)?;
        Ok(route)
    });
    sent.await.map(Json)
}

fn nobody_at_work() -> ApiError {
    ApiError::conflict("nobody_at_work", "no agent works on the task now")
}

/// What was promised for the next message leaves with the one `to` just got, when it is the
/// agent in charge.
pub(super) fn send_promised(core: &Core, task: &TaskId, to: &AgentRef) -> ApiResult<()> {
    let board = core.board();
    let record = board.tasks.get(task).ok_or_else(|| unknown_task(task))?;
    let points = promised(core, record, PointPromise::NextBatch);
    if points.is_empty() || record.is_closed() || recipient(core, record).as_ref() != Some(to) {
        return Ok(());
    }
    give(core, task, &points, to)
}

/// The points that leave by themselves at this moment.
pub(in crate::api) fn promised<'a>(
    core: &Core,
    record: &'a TaskRecord,
    when: PointPromise,
) -> Vec<&'a TaskPoint> {
    let points = record.points.iter();
    points
        .filter(|p| p.promised == Some(when) && can_leave(core, p))
        .collect()
}

/// `ids`, then the points promised for this moment.
pub(in crate::api) fn with_promised(
    core: &Core,
    record: &TaskRecord,
    ids: &[u64],
    when: PointPromise,
) -> Vec<u64> {
    let mut all = ids.to_vec();
    for point in promised(core, record, when) {
        if !ids.iter().any(|id| point.is(*id)) {
            all.push(point.id);
        }
    }
    all
}

/// Gives the points to the agent that leads the work. `false`: nobody works. The caller holds the
/// gate of the task.
pub(in crate::api) fn give_to_lead(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    ids: &[u64],
) -> ApiResult<bool> {
    let Some(to) = recipient(core, record) else {
        return Ok(false);
    };
    give(core, task, &chosen(core, record, ids)?, &to)?;
    Ok(true)
}

/// The caller holds the gate of the task.
fn give(core: &Core, task: &TaskId, points: &[&TaskPoint], to: &AgentRef) -> ApiResult<()> {
    let runtime = core.task(task)?;
    let text = words(&runtime.folder, points);
    let id = new_message_id();
    let intent = announce(
        core,
        task,
        points.iter().map(|p| p.id).collect(),
        PointsTo::Agent {
            execution: to.execution.clone(),
            agent: to.agent.clone(),
            message: id.clone(),
        },
    )?;
    let sent = core
        .engine
        .send_tracked_message(&to.execution, &to.agent, id, text);
    let run = sent.is_ok().then_some(&to.execution);
    closed(core, task, &intent, run);
    match sent {
        // It may have read the message before the journal said that the points were in it.
        Ok(_) => settle(core, task),
        Err(
            EngineError::UnknownExecution(_)
            | EngineError::UnknownAgent(_)
            | EngineError::AgentNotRunning(_),
        ) => Err(nobody_at_work()),
        Err(e) => Err(e.into()),
    }
}

/// What the agent reads. The pictures of the points are files of the task: a message does not
/// bring them, so it says where they are.
pub(in crate::api) fn words(folder: &TaskLayout, points: &[&TaskPoint]) -> String {
    let files = folder.files().display().to_string();
    points_for_agent(points).replace("](attachments/", &format!("]({files}/"))
}
