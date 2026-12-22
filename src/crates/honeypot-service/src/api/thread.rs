//! The thread of a task (spec §8): what was said, asked and published in it, over all its
//! runs, and where a message of the human goes. No model decides here, only rules.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::projection::{
    PendingKind, TaskRecord, ThreadEntry, ThreadItem, run_thread, task_thread,
};
use honeypot_core::{
    AgentRef, Attachment, ExecutionEvent, ExecutionId, HumanAnswer, HumanRequestKind,
    MessageDelivery, RequestId, TaskEvent, TaskId,
};
use honeypot_engine::tools::AgentInfo;
use honeypot_harness::UserMessage;
use serde::{Deserialize, Serialize};

use super::control::{AgentsView, agents_view};
use super::sessions::MessageBody;
use super::tasks::unknown_task;
use super::{ApiJson, ApiQuery, task_id};
use crate::AppState;
use crate::core::{Core, lock};
use crate::error::{ApiError, ApiResult};

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// The thread of a run. It is folded again only when its journal grew: the journal holds
/// every tool call, and the thread is read at each event of the task.
fn run_entries(core: &Core, execution: &ExecutionId) -> ApiResult<Arc<Vec<ThreadEntry>>> {
    let Some(exec) = core.exec_ref(execution) else {
        return Ok(Arc::default());
    };
    let path = exec.folder.run_events(execution);
    let size = std::fs::metadata(&path).map_or(0, |m| m.len());
    if let Some((_, entries)) = lock(&core.threads)
        .get(execution)
        .filter(|(known, _)| *known == size)
    {
        return Ok(Arc::clone(entries));
    }
    let events = honeypot_store::read_from::<ExecutionEvent>(&path, 1)?;
    let entries = Arc::new(run_thread(execution, &events));
    lock(&core.threads).insert(execution.clone(), (size, Arc::clone(&entries)));
    Ok(entries)
}

#[derive(Debug, Default, Deserialize)]
pub struct ThreadQuery {
    /// Only the last entries.
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Serialize)]
pub struct ThreadView {
    /// Oldest first.
    entries: Vec<ThreadEntry>,
    /// How many there are without `limit`.
    total: usize,
    /// The agent that gets a message written to the task now; `null` when nobody works.
    recipient: Option<AgentRef>,
}

/// `GET /tasks/{t}/thread[?limit=]`.
pub async fn get(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiQuery(query): ApiQuery<ThreadQuery>,
) -> ApiResult<Json<ThreadView>> {
    let core = &state.core;
    let task = task_id(task);
    let board = core.board();
    let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
    let folder = &core.task(&task)?.folder;
    let mut entries = task_thread(&honeypot_store::read_from::<TaskEvent>(folder.events(), 1)?);
    for run in &record.executions {
        entries.extend(run_entries(core, &run.execution)?.iter().cloned());
    }
    entries.sort_by_key(|e| e.ts);
    let total = entries.len();
    if let Some(limit) = query.limit {
        // What waits for the human shows whatever its age.
        let old = total.saturating_sub(limit);
        let mut index = 0;
        entries.retain(|e| {
            index += 1;
            index > old || waits(&e.item)
        });
    }
    Ok(Json(ThreadView {
        entries,
        total,
        recipient: recipient(core, record),
    }))
}

fn waits(item: &ThreadItem) -> bool {
    match item {
        ThreadItem::Permission { .. } => true,
        ThreadItem::Question {
            answer, withdrawn, ..
        } => answer.is_none() && !withdrawn,
        _ => false,
    }
}

/// `GET /tasks/{t}/agents`: the agents of every run, oldest run first.
pub async fn agents(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Vec<AgentsView>>> {
    let core = &state.core;
    let task = task_id(task);
    let board = core.board();
    let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
    let views = record
        .executions
        .iter()
        // A run journaled in the task but cut before its first event has no agent.
        .filter(|run| core.exec_state(&run.execution).is_some())
        .map(|run| agents_view(core, &run.execution))
        .collect::<ApiResult<_>>()?;
    Ok(Json(views))
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// The agents a message can reach now, run by run.
fn reachable(core: &Core, record: &TaskRecord) -> Vec<(bool, AgentRef, AgentInfo)> {
    record
        .executions
        .iter()
        .flat_map(|run| {
            core.engine
                .agents(&run.execution)
                .into_iter()
                .filter(|info| {
                    core.engine
                        .agent_session(&run.execution, info.id.as_str())
                        .is_some()
                })
                .map(|info| {
                    let agent = AgentRef {
                        execution: run.execution.clone(),
                        agent: info.id.to_string(),
                    };
                    (run.origin.is_none(), agent, info)
                })
        })
        .collect()
}

/// Who answers for the task: its only agent, or the one in charge.
fn recipient(core: &Core, record: &TaskRecord) -> Option<AgentRef> {
    let agents = reachable(core, record);
    let in_charge = agents
        .iter()
        .rev()
        .find(|(of_human, _, info)| *of_human && info.parent.is_none());
    in_charge
        .or_else(|| agents.iter().rev().find(|(_, _, i)| i.parent.is_none()))
        .or(agents.first())
        .map(|(_, agent, _)| agent.clone())
}

#[derive(Deserialize)]
pub struct WriteBody {
    /// The agent to write to; absent: HoneyPot chooses.
    #[serde(default)]
    to: Option<AgentRef>,
    #[serde(flatten)]
    message: MessageBody,
}

#[derive(Serialize)]
pub struct Written {
    /// The agent that gets it.
    to: AgentRef,
    /// The message answered this question of the agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    answered: Option<RequestId>,
    delivery: MessageDelivery,
    attachments: Vec<Attachment>,
}

/// `POST /tasks/{t}/messages`.
pub async fn write(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<WriteBody>,
) -> ApiResult<(StatusCode, Json<Written>)> {
    let core = &state.core;
    let task = task_id(task);
    let board = core.board();
    let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
    let to = match body.to {
        Some(to) => {
            belongs(record, &task, &to)?;
            to
        }
        None => recipient(core, record).ok_or_else(|| {
            ApiError::conflict("nobody_to_write_to", "no agent works on the task now")
        })?,
    };
    Ok((
        StatusCode::CREATED,
        Json(deliver(core, to, body.message.into())?),
    ))
}

fn belongs(record: &TaskRecord, task: &TaskId, agent: &AgentRef) -> ApiResult<()> {
    match record.execution(&agent.execution) {
        Some(_) => Ok(()),
        None => Err(ApiError::not_found(
            "unknown_execution",
            format!("no execution {} in task {task}", agent.execution),
        )),
    }
}

/// The oldest question `agent` waits on.
fn open_question(core: &Core, agent: &AgentRef) -> Option<RequestId> {
    let state = core.engine.state(&agent.execution)?;
    state
        .pending
        .iter()
        .filter(|(_, p)| {
            matches!(
                &p.kind,
                PendingKind::Human { kind: HumanRequestKind::AskHuman, agent: Some(a), .. }
                    if *a == agent.agent
            )
        })
        .min_by_key(|(_, p)| p.seq)
        .map(|(request, _)| request.clone())
}

/// Hands a message to an agent. An agent that waits on its question reads nothing else, so
/// the text answers it.
fn deliver(core: &Core, to: AgentRef, message: UserMessage) -> ApiResult<Written> {
    let question = open_question(core, &to).filter(|_| !message.text.trim().is_empty());
    let Some(request) = question else {
        let sent = core
            .engine
            .send_message(&to.execution, &to.agent, message)?;
        return Ok(Written {
            to,
            answered: None,
            delivery: sent.delivery,
            attachments: sent.attachments,
        });
    };
    let mut written = Written {
        to: to.clone(),
        answered: Some(request.clone()),
        delivery: MessageDelivery::Immediate,
        attachments: Vec::new(),
    };
    // An answer is text only: its images go ahead of it.
    if !message.images.is_empty() {
        let images = UserMessage {
            text: String::new(),
            images: message.images,
        };
        let sent = core.engine.send_message(&to.execution, &to.agent, images)?;
        written.delivery = sent.delivery;
        written.attachments = sent.attachments;
    }
    core.engine.answer_human(
        &to.execution,
        &request,
        HumanAnswer::Reply { text: message.text },
    )?;
    Ok(written)
}
