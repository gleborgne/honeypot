//! The points a message carries to an agent, until it reads them. The journal of the run says
//! what became of the message: it is asked before anything is decided, so that a point is never
//! lost with an agent that leaves, nor given to two of them.

use std::collections::BTreeMap;
use std::sync::Arc;

use honeypot_core::projection::{TaskPoint, TaskRecord, holds_point};
use honeypot_core::{
    Actor, AgentRef, ExecutionEvent, ExecutionId, ExecutionStatus, MessageDelivery, PointChange,
    PointChanged, PointPromise, PointsPromised, PointsReceived, TaskEvent, TaskId,
};
use honeypot_engine::EngineError;
use honeypot_store::{StoreError, TaskLayout};

use super::send::{self, words};
use super::sending::{run_events, settle};
use crate::api::documents::take_back;
use crate::core::{Core, TaskRuntime, lock};
use crate::error::{ApiError, ApiResult};

/// A message: its agent and its id.
type Carrier = (AgentRef, String);

/// What the journal of the run says of a message.
#[derive(Debug, PartialEq, Eq)]
enum Fate {
    Read,
    /// Nobody read it yet; this is what it says now.
    Waits(String),
    Gone,
}

fn carrier(point: &TaskPoint) -> Option<Carrier> {
    let (execution, agent, message) = point.carried_by()?;
    let to = AgentRef {
        execution: execution.clone(),
        agent: agent.to_owned(),
    };
    Some((to, message.to_owned()))
}

/// The points on their way, by the message that carries them.
fn on_their_way(record: &TaskRecord) -> BTreeMap<Carrier, Vec<u64>> {
    let mut messages: BTreeMap<Carrier, Vec<u64>> = BTreeMap::new();
    for point in &record.points {
        if let Some(message) = carrier(point) {
            messages.entry(message).or_default().push(point.id);
        }
    }
    messages
}

fn fate(folder: &TaskLayout, (to, id): &Carrier) -> Result<Fate, StoreError> {
    let mut fate = Fate::Gone;
    for e in run_events(folder, &to.execution)? {
        match e.event {
            ExecutionEvent::HumanMessage {
                id: sent,
                text,
                delivery,
                ..
            } if sent == *id => {
                fate = match delivery {
                    MessageDelivery::Immediate => Fate::Read,
                    MessageDelivery::NextTurn => Fate::Waits(text),
                };
            }
            ExecutionEvent::HumanMessageEdited { message, text, .. } if message == *id => {
                fate = Fate::Waits(text);
            }
            // A stopped turn may give it back: the agent had it before its eyes all the same.
            ExecutionEvent::HumanMessageDelivered { message, .. } if message == *id => {
                return Ok(Fate::Read);
            }
            ExecutionEvent::HumanMessageRemoved { message, .. } if message == *id => {
                return Ok(Fate::Gone);
            }
            _ => {}
        }
    }
    Ok(fate)
}

/// Journals the points an agent has read since. Agents ask for it before they answer: the news
/// of the reception may come after them. The caller holds the documents of the task.
pub(in crate::api) fn note_received(
    core: &Core,
    task: &TaskId,
    runtime: &TaskRuntime,
) -> ApiResult<bool> {
    let messages = runtime.read(|state| state.record.as_ref().map(on_their_way));
    let mut news = false;
    for (message, ids) in messages.unwrap_or_default() {
        // Not known now: the next occasion says it.
        if fate(&runtime.folder, &message).is_ok_and(|fate| fate == Fate::Read) {
            let AgentRef { execution, agent } = message.0;
            let received = PointsReceived {
                ids,
                execution,
                agent,
            };
            core.append_task(task, TaskEvent::PointsReceived(received))?;
            news = true;
        }
    }
    Ok(news)
}

/// Brings the points up to date with the messages that carry them. The caller holds the gate.
pub(super) fn look(core: &Core, task: &TaskId) -> ApiResult<()> {
    follow(core, task, false)
}

/// The same before a launch: what waits for an agent of an interrupted run goes with the new
/// one instead.
pub(in crate::api) fn reclaim(core: &Core, task: &TaskId) -> ApiResult<()> {
    follow(core, task, true)
}

fn follow(core: &Core, task: &TaskId, interrupted_too: bool) -> ApiResult<()> {
    let runtime = core.task(task)?;
    let messages = || runtime.read(|state| state.record.as_ref().map(on_their_way));
    if messages().is_none_or(|m| m.is_empty()) {
        return Ok(());
    }
    {
        let _guard = lock(&runtime.documents);
        note_received(core, task, &runtime)?;
    }
    for (message, ids) in messages().unwrap_or_default() {
        // The agent may have it: these points stay on their way until the journal can be read.
        let Ok(fate) = fate(&runtime.folder, &message) else {
            continue;
        };
        match fate {
            Fate::Read => {}
            Fate::Gone => taken_back(core, task, &ids)?,
            Fate::Waits(text) => {
                // The service stopped between the message and the journal of the task.
                let (kept, left): (Vec<u64>, Vec<u64>) =
                    ids.into_iter().partition(|id| holds_point(&text, *id));
                taken_back(core, task, &left)?;
                let to = &message.0;
                let comes_back = !interrupted_too
                    && core.exec_status(&to.execution) == Some(ExecutionStatus::Interrupted);
                if !kept.is_empty() && !comes_back && !is_live(core, to) {
                    give_back(core, task, &message, &kept)?;
                }
            }
        }
    }
    Ok(())
}

fn is_live(core: &Core, to: &AgentRef) -> bool {
    let agents = core.engine.agents(&to.execution);
    let mut agents = agents.iter();
    agents.any(|a| a.id.as_str() == to.agent && a.status.is_live())
}

/// The agent left without reading the message: the points are available again, and leave with
/// the next occasion. `false`: it had read it after all.
fn give_back(core: &Core, task: &TaskId, (to, message): &Carrier, ids: &[u64]) -> ApiResult<bool> {
    if !take_back(core, to, message)? {
        received_after_all(core, task)?;
        return Ok(false);
    }
    taken_back(core, task, ids)?;
    promise(core, task, ids.to_vec(), Some(PointPromise::NextBatch))?;
    Ok(true)
}

fn received_after_all(core: &Core, task: &TaskId) -> ApiResult<()> {
    let runtime = core.task(task)?;
    let _guard = lock(&runtime.documents);
    note_received(core, task, &runtime).map(|_| ())
}

fn taken_back(core: &Core, task: &TaskId, ids: &[u64]) -> ApiResult<()> {
    for &id in ids {
        let change = PointChange::TakenBack;
        core.append_task(task, TaskEvent::PointChanged(PointChanged { id, change }))?;
    }
    Ok(())
}

pub(super) fn promise(
    core: &Core,
    task: &TaskId,
    ids: Vec<u64>,
    to: Option<PointPromise>,
) -> ApiResult<()> {
    core.append_task(task, TaskEvent::PointsPromised(PointsPromised { ids, to }))?;
    Ok(())
}

/// Removes a point from an unread message before it is judged.
pub(in crate::api) fn remove_from_message(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    point: &TaskPoint,
) -> ApiResult<()> {
    rewrite(core, task, record, point, None).map(drop)
}

/// Changes the message that carries `point`, before the journal of the task says anything: the
/// agent gets `new` in its place, or nothing about it. `false`: it had read it, and the journal
/// says so now. Nothing to do for a point that is not on its way.
pub(super) fn rewrite(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    point: &TaskPoint,
    new: Option<&TaskPoint>,
) -> ApiResult<bool> {
    let Some(message) = carrier(point) else {
        return Ok(true);
    };
    let same = |p: &&TaskPoint| carrier(p).as_ref() == Some(&message);
    let ids: Vec<u64> = record.points.iter().filter(same).map(|p| p.id).collect();
    let left: Vec<&TaskPoint> = (record.points.iter().filter(same))
        .filter_map(|p| if p.id == point.id { new } else { Some(p) })
        .collect();
    if left.is_empty() {
        let (to, id) = &message;
        if !take_back(core, to, id)? {
            received_after_all(core, task)?;
            return Ok(false);
        }
        taken_back(core, task, &[point.id])?;
        return Ok(true);
    }
    let (to, id) = &message;
    let folder = &core.task(task)?.folder;
    let text = words(folder, &left);
    match core.engine.edit_message(&to.execution, &to.agent, id, text) {
        Ok(()) if new.is_some() => Ok(true),
        Ok(()) => taken_back(core, task, &[point.id]).map(|()| true),
        Err(EngineError::MessageDelivered(_)) => {
            received_after_all(core, task)?;
            Ok(false)
        }
        // Its agent does not work now: the others leave at the next occasion.
        Err(
            EngineError::UnknownExecution(_)
            | EngineError::UnknownAgent(_)
            | EngineError::AgentNotRunning(_),
        ) => {
            let given = give_back(core, task, &message, &ids)?;
            if given && new.is_none() {
                promise(core, task, vec![point.id], None)?;
            }
            Ok(given)
        }
        Err(e) => Err(e.into()),
    }
}

/// Refuses to rewrite a message that carries points: they would say something else.
pub(in crate::api) fn check_no_points(
    core: &Core,
    execution: &ExecutionId,
    message: &str,
) -> ApiResult<()> {
    let run = core.exec_ref(execution);
    let task = run.and_then(|run| core.task(&run.task).ok());
    let carries = task.is_some_and(|task| {
        task.read(|state| {
            let points = state.record.iter().flat_map(|r| &r.points);
            points.filter_map(carrier).any(|(_, id)| id == message)
        })
    });
    match carries {
        true => Err(ApiError::conflict(
            "points_message",
            "this message carries points of the task: change them there",
        )),
        false => Ok(()),
    }
}

/// An agent reads a message, or leaves. What the human promised for the next message leaves
/// right after one of theirs.
pub(crate) fn on_execution_event(
    core: &Arc<Core>,
    execution: &ExecutionId,
    event: &ExecutionEvent,
) {
    let heard = match event {
        ExecutionEvent::HumanMessage {
            agent,
            id,
            delivery: MessageDelivery::Immediate,
            ..
        }
        | ExecutionEvent::HumanMessageDelivered {
            agent, message: id, ..
        } => Some((agent.clone(), id.clone())),
        ExecutionEvent::HumanMessageRemoved { .. } => None,
        ExecutionEvent::AgentStatusChanged { status, .. } if !status.is_live() => None,
        ExecutionEvent::StatusChanged {
            status:
                ExecutionStatus::Succeeded | ExecutionStatus::Failed | ExecutionStatus::Cancelled,
            ..
        } => None,
        _ => return,
    };
    let Some(run) = core.exec_ref(execution) else {
        return;
    };
    let Ok(runtime) = core.task(&run.task) else {
        return;
    };
    let concerned = runtime.read(|state| {
        // A sending that is not closed yet names its points in its intention only.
        !state.sending.is_empty()
            || state.record.iter().flat_map(|r| &r.points).any(|p| {
                let promised = p.promised == Some(PointPromise::NextBatch) && heard.is_some();
                promised || p.carried_by().is_some_and(|(run, ..)| run == execution)
            })
    });
    if !concerned {
        return;
    }
    let (core, execution) = (Arc::clone(core), execution.clone());
    tokio::spawn(async move {
        let _gate = runtime.gate.lock().await;
        let task = run.task.clone();
        let following = tokio::task::spawn_blocking(move || {
            settle(&core, &run.task)?;
            let Some((agent, message)) = heard else {
                return Ok(());
            };
            let to = AgentRef { execution, agent };
            match is_of_human(&run.folder, &to.execution, &message)? {
                true => send::send_promised(&core, &run.task, &to),
                false => Ok(()),
            }
        });
        match following.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!(task = %task, error = %e.message, "following the points"),
            Err(e) => tracing::warn!(task = %task, error = %e, "following the points"),
        }
    });
}

/// The human wrote it, and it is not one that carries points.
fn is_of_human(folder: &TaskLayout, run: &ExecutionId, message: &str) -> Result<bool, StoreError> {
    Ok(run_events(folder, run)?.iter().any(|e| {
        matches!(&e.event, ExecutionEvent::HumanMessage { id, by: Actor::Human, text, .. }
            if id == message && honeypot_core::projection::before_points(text).is_none())
    }))
}
