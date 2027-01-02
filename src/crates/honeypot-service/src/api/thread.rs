//! The thread of a task (spec §8): what was said, asked and published in it, over all its
//! runs, and where a message of the human goes. No model decides here, only rules.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_core::answered::DeviceRef;
use honeypot_core::projection::requests::{RunRequests, TaskRequests, task_requests};
use honeypot_core::projection::{
    PendingKind, TaskRecord, ThreadEntry, ThreadItem, run_thread, task_thread,
};
use honeypot_core::sent::pictures_ahead;
use honeypot_core::{
    AgentRef, Attachment, ExecutionId, HumanAnswer, HumanRequestKind, MessageDelivery, RequestId,
    TaskEvent, TaskId,
};
use honeypot_engine::ReviewWords;
use honeypot_engine::messages::{AnswerOrigin, Sending};
use honeypot_engine::tools::AgentInfo;
use honeypot_harness::UserMessage;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use super::afterword::{last_in_charge, write_to};
use super::control::{AgentsView, project_agents};
use super::documents::discussed;
use super::receipts::{Before, once};
use super::sessions::MessageBody;
use super::tasks::unknown_task;
use super::{ApiJson, ApiQuery, task_id};
use crate::AppState;
use crate::core::{Core, lock};
use crate::error::{ApiError, ApiResult};
use crate::task_concierge;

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
    let slot = lock(&core.threads).slot(&path);
    let mut cached = lock(&slot);
    let size = std::fs::metadata(&path).ok().map(|m| m.len());
    if let Some((_, entries)) = cached.as_ref().filter(|(known, _)| Some(*known) == size) {
        return Ok(Arc::clone(entries));
    }
    let events = core.transcript.outline(execution, &path)?;
    let entries = Arc::new(run_thread(execution, &events));
    *cached = size.map(|size| (size, Arc::clone(&entries)));
    Ok(entries)
}

/// The whole thread, oldest first.
pub(crate) fn thread_of(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
) -> ApiResult<Vec<ThreadEntry>> {
    Ok(thread_page(core, task, record, None)?.0)
}

/// Sort references so a short page never copies discarded messages or their images.
fn thread_page(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    limit: Option<usize>,
) -> ApiResult<(Vec<ThreadEntry>, usize, Option<ThreadEntry>)> {
    let runtime = core.task(task)?;
    let path = runtime.folder.events();
    let slot = lock(&core.threads).slot(&path);
    let mut cache = lock(&slot);
    let size = std::fs::metadata(&path).ok().map(|m| m.len());
    let task_entries = match &*cache {
        Some((known, entries)) if Some(*known) == size => Arc::clone(entries),
        _ => {
            let entries = Arc::new(task_thread(&honeypot_store::read_from::<TaskEvent>(
                &path, 1,
            )?));
            *cache = size.map(|size| (size, Arc::clone(&entries)));
            entries
        }
    };
    drop(cache);
    let mut journals = vec![task_entries];
    for run in &record.executions {
        journals.push(run_entries(core, &run.execution)?);
    }
    let mut entries: Vec<_> = journals.iter().flat_map(|journal| journal.iter()).collect();
    entries.sort_by_key(|e| e.ts);
    let total = entries.len();
    let latest_request = entries
        .iter()
        .rev()
        .find(|entry| matches!(&entry.item, ThreadItem::Message { from, .. } if from.is_human()))
        .map(|entry| (*entry).clone());
    let old = total.saturating_sub(limit.unwrap_or(total));
    let page = entries
        .into_iter()
        .enumerate()
        .filter(|(index, entry)| *index >= old || waits(&entry.item))
        .map(|(_, entry)| entry.clone())
        .collect();
    Ok((page, total, latest_request))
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
    requests: Option<TaskRequests>,
    /// How many there are without `limit`.
    total: usize,
    /// The agent that gets a message written to the task: one at work, or else the last one
    /// in charge, which takes its conversation up again. `null`: nobody ever worked.
    recipient: Option<AgentRef>,
    /// The concierge reads the messages written to the task, and the questions first.
    concierge: bool,
    /// The questions it looks at now, and until when; the human may answer anyway.
    held: BTreeMap<RequestId, Timestamp>,
}

/// `GET /tasks/{t}/thread[?limit=]`.
pub async fn get(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiQuery(query): ApiQuery<ThreadQuery>,
) -> ApiResult<Json<ThreadView>> {
    journal_read(move || read_view(&state.core, task_id(task), query.limit)).await
}

/// Bound disk and projection work across all journal routes. A cancelled request
/// keeps its permit until its blocking work has actually finished.
pub(super) async fn journal_read<T: Send + 'static>(
    read: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    static READS: Semaphore = Semaphore::const_new(4);
    read_within(&READS, read).await
}

/// [`journal_read`] for the conversation someone looks at: it never waits behind the other reads.
pub(super) async fn conversation_read<T: Send + 'static>(
    read: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    static READS: Semaphore = Semaphore::const_new(2);
    read_within(&READS, read).await
}

async fn read_within<T: Send + 'static>(
    places: &'static Semaphore,
    read: impl FnOnce() -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    let permit = places.acquire().await.map_err(ApiError::internal)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        read()
    })
    .await
    .map_err(ApiError::internal)?
}

fn read_view(core: &Core, task: TaskId, limit: Option<usize>) -> ApiResult<Json<ThreadView>> {
    let board = core.board();
    let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
    let (entries, total, latest_request) = thread_page(core, &task, record, limit)?;
    let recipient = recipient(core, record).or_else(|| last_in_charge(core, record));
    let runs: Vec<_> = record
        .executions
        .iter()
        .filter_map(|run| {
            core.read_exec(&run.execution, |state| {
                RunRequests::of(&run.execution, state)
            })
        })
        .collect();
    let requests = task_requests(
        &record.description,
        record.created_at,
        latest_request.as_slice(),
        &runs,
        recipient.as_ref(),
    );
    Ok(Json(ThreadView {
        entries,
        requests,
        total,
        recipient,
        concierge: task_concierge::attends(core, record),
        held: task_concierge::held(core, &task),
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
    journal_read(move || {
        let core = &state.core;
        let task = task_id(task);
        let board = core.board();
        let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
        let open: std::collections::HashSet<_> =
            core.engine.open_executions().into_iter().collect();
        let views = record
            .executions
            .iter()
            .filter_map(|run| {
                let id = &run.execution;
                // Do not call the engine under the journal lock. Runs cut before
                // their first event have no state and contribute no lanes.
                let current = open.contains(id).then(|| core.engine.agents(id));
                core.read_exec(id, |st| project_agents(id, st, current.clone()))
            })
            .collect();
        Ok(Json(views))
    })
    .await
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

/// The agents a message can reach now, run by run.
pub(super) fn reachable(core: &Core, record: &TaskRecord) -> Vec<(bool, AgentRef, AgentInfo)> {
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

/// Who answers for the task among those at work: its only agent, or the one in charge.
pub(crate) fn recipient(core: &Core, record: &TaskRecord) -> Option<AgentRef> {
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
    /// The paired phone it comes from.
    #[serde(default)]
    device: Option<DeviceRef>,
}

#[derive(Serialize)]
pub struct Written {
    /// The agent that gets it; `null`: the concierge reads it first.
    to: Option<AgentRef>,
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
    let core = Arc::clone(&state.core);
    let key = body.message.id.clone();
    let written = once(&state.core, key, |id| async move {
        write_once(&core, task_id(task), body, id).await
    });
    Ok((StatusCode::CREATED, Json(written.await?)))
}

async fn write_once(
    core: &Arc<Core>,
    task: TaskId,
    body: WriteBody,
    id: Option<String>,
) -> ApiResult<Written> {
    let board = core.board();
    let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
    let sending = Sending {
        hold: body.message.hold,
        id,
    };
    let message: UserMessage = body.message.into();
    let before = match &sending.id {
        Some(id) => Before::of_task(core, &task, record, id)?,
        None => None,
    };
    if let Some(before) = before {
        before.check(body.to.as_ref(), &message)?;
        return again(core, before, message, sending, body.device).await;
    }
    // The concierge only reads text.
    if body.to.is_none()
        && message.images.is_empty()
        && !message.text.trim().is_empty()
        && task_concierge::attends(core, record)
    {
        task_concierge::message(core, &task, sending.id, message.text, body.device)?;
        return Ok(Written {
            to: None,
            answered: None,
            delivery: MessageDelivery::Immediate,
            attachments: Vec::new(),
        });
    }
    let to = match body.to {
        Some(to) => {
            belongs(record, &task, &to)?;
            to
        }
        None => recipient(core, record)
            .or_else(|| last_in_charge(core, record))
            .ok_or_else(|| {
                ApiError::conflict("nobody_to_write_to", "no agent worked on the task")
            })?,
    };
    deliver(core, to, message, sending, body.device).await
}

/// The same message once more: what was done is not done again, what was not is.
async fn again(
    core: &Core,
    before: Before,
    mut message: UserMessage,
    sending: Sending,
    device: Option<DeviceRef>,
) -> ApiResult<Written> {
    if let (true, Some(to)) = (before.only_pictures, &before.to) {
        message.images.clear();
        let mut written = deliver(core, to.clone(), message, sending, device).await?;
        written.delivery = before.delivery;
        written.attachments = before.attachments;
        return Ok(written);
    }
    before.finish(core, &message, &sending).await?;
    Ok(Written {
        to: before.to,
        answered: before.answered,
        delivery: before.delivery,
        attachments: before.attachments,
    })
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

/// The oldest question `agent` waits on, among those asked before `written` if given.
pub(super) fn open_question(
    core: &Core,
    agent: &AgentRef,
    written: Option<jiff::Timestamp>,
) -> Option<RequestId> {
    let state = core.engine.state(&agent.execution)?;
    state
        .pending
        .iter()
        .filter(|(_, p)| {
            matches!(
                &p.kind,
                PendingKind::Human { kind: HumanRequestKind::AskHuman, agent: Some(a), .. }
                    if *a == agent.agent
            ) && written.is_none_or(|at| p.requested_at <= at)
        })
        .min_by_key(|(_, p)| p.seq)
        .map(|(request, _)| request.clone())
}

/// Hands to an agent what the human wrote to the task at `written`, when the concierge did not
/// do it. It answers a question only if the human could have read that question.
pub(crate) fn hand_over(
    core: &Core,
    to: &AgentRef,
    text: String,
    written: jiff::Timestamp,
    device: Option<DeviceRef>,
) -> ApiResult<()> {
    if let Some(request) = open_question(core, to, Some(written)) {
        reply(core, to, &request, text, device)?;
    } else {
        let text = format!("The user wrote to the task:\n\n{text}");
        let sent = core
            .engine
            .send_concierge_message(&to.execution, &to.agent, text)?;
        discussed(core, to, &sent.id);
    }
    Ok(())
}

/// The images left and the words did not: sending it all again would send the images twice.
fn half_sent(refusal: &ApiError) -> ApiError {
    let detail = &refusal.message;
    ApiError::conflict(
        "partly_sent",
        format!("the images were sent, not the text: {detail}"),
    )
}

/// Answers the question of an agent; the journal says from where.
fn reply(
    core: &Core,
    to: &AgentRef,
    request: &RequestId,
    text: String,
    from: impl Into<AnswerOrigin>,
) -> ApiResult<()> {
    let (answer, words) = (HumanAnswer::Reply { text }, ReviewWords::default());
    core.engine
        .answer_gate_from(&to.execution, request, answer, words, from)?;
    Ok(())
}

/// Hands a message to an agent. An agent that waits on its question reads nothing else, so
/// the text answers it.
async fn deliver(
    core: &Core,
    to: AgentRef,
    message: UserMessage,
    sending: Sending,
    device: Option<DeviceRef>,
) -> ApiResult<Written> {
    let question = open_question(core, &to, None).filter(|_| !message.text.trim().is_empty());
    let Some(request) = question else {
        let sent = write_to(core, &to.execution, &to.agent, message, sending).await?;
        discussed(core, &to, &sent.id);
        return Ok(Written {
            to: Some(to),
            answered: None,
            delivery: sent.delivery,
            attachments: sent.attachments,
        });
    };
    let mut written = Written {
        to: Some(to.clone()),
        answered: Some(request.clone()),
        delivery: MessageDelivery::Immediate,
        attachments: Vec::new(),
    };
    // An answer is text only: its images go ahead of it.
    let ahead = !message.images.is_empty();
    if ahead {
        let images = UserMessage {
            text: String::new(),
            images: message.images,
        };
        let ahead_of_it = Sending {
            hold: false,
            id: sending.id.as_deref().map(pictures_ahead),
        };
        let sent = core
            .engine
            .send_message(&to.execution, &to.agent, images, ahead_of_it)?;
        written.delivery = sent.delivery;
        written.attachments = sent.attachments;
    }
    let from = AnswerOrigin {
        device,
        message: sending.id.clone(),
    };
    match reply(core, &to, &request, message.text.clone(), from) {
        Ok(()) => Ok(written),
        // Answered meanwhile: with an id, the words follow their pictures as a message.
        Err(refusal) if ahead && sending.id.is_some() => {
            let text = UserMessage::text(message.text);
            let sent = write_to(core, &to.execution, &to.agent, text, sending).await;
            sent.map_err(|_| half_sent(&refusal))?;
            written.answered = None;
            Ok(written)
        }
        Err(refusal) if ahead => Err(half_sent(&refusal)),
        Err(refusal) => Err(refusal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_whose_images_left_alone_says_so_and_why() {
        // Not `not_confirmed`: here, it is known what was sent.
        let refusal = half_sent(&ApiError::conflict("already_answered", "too late"));
        assert_eq!(refusal.code, "partly_sent");
        assert!(refusal.message.contains("too late"), "{}", refusal.message);
    }
}
