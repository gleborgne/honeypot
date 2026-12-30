//! One wake-up of the concierge of a task: start, run, end, and what it says.

use crate::api::{hand_over, recipient};
use crate::concierge::{WakeSession, excerpt};
use crate::core::{Core, lock};
use crate::error::ApiError;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::concierge::{ConciergeEvent, WakeReason};
use honeypot_core::{Actor, RequestId, TaskEvent, TaskId};
use honeypot_engine::{ConciergeOutcome, ConciergeRun, ConciergeWork};
use jiff::Timestamp;
use std::sync::Arc;

use super::{
    Messages, News, SLOT_WAIT, WAKE_MAX, WAKE_PREFIX, Wake, agent_now, is_pending, prompt, release,
};

/// Longest part of a message that a notice repeats.
const NOTICE_CHARS: usize = 200;

/// Starts a wake-up when there are news and none runs.
pub(super) fn start(core: &Arc<Core>, task: &TaskId) {
    let id = format!("{WAKE_PREFIX}{}", uuid::Uuid::new_v4());
    let seen = {
        let mut desks = lock(&core.desks.desks);
        let Some(desk) = desks.get_mut(task) else {
            return;
        };
        if desk.wake.is_some() {
            return;
        }
        // The human answered or got the question meanwhile.
        let mut news = std::mem::take(&mut desk.news);
        news.retain(|n| match n {
            News::Question(request) => desk
                .questions
                .get(request)
                .is_some_and(|q| q.held_until.is_some() && is_pending(core, &q.execution, request)),
            _ => true,
        });
        if news.is_empty() {
            return;
        }
        let questions = news.iter().filter_map(|n| match n {
            News::Question(request) => Some(request.clone()),
            _ => None,
        });
        let written = news.iter().filter_map(|n| match n {
            News::Message {
                id,
                text,
                at,
                device,
            } => Some((id.clone(), text.clone(), *at, device.clone())),
            _ => None,
        });
        desk.wake = Some(Wake {
            messages: Messages::new(written),
            id: id.clone(),
            labels: questions
                .enumerate()
                .map(|(n, request)| (format!("Q{}", n + 1), request))
                .collect(),
            news,
            actions: 0,
            edits: 0,
        });
        desk.seen.replace(core.now())
    };
    let (core, task) = (Arc::clone(core), task.clone());
    tokio::spawn(async move {
        if let Err(reason) = run(&core, &task, &id, seen).await {
            tracing::info!(%task, wake = %id, reason, "the concierge did not handle everything");
        }
        let (at, on) = (Arc::clone(&core), task.clone());
        // Files and journals are read and written.
        let _ = tokio::task::spawn_blocking(move || finish(&at, &on)).await;
        start(&core, &task);
    });
}

async fn run(
    core: &Arc<Core>,
    task: &TaskId,
    wake: &str,
    seen: Option<Timestamp>,
) -> Result<(), String> {
    let mut agent = agent_now(core).ok_or("off, or without budget or quota")?;
    let at = core.now();
    // Another task may take the last one while the message is written.
    if !core.concierge.reserve_task_wake(at) {
        return Err("without budget".to_owned());
    }
    let prompt = match prepare(core, task, wake, seen, &agent).await {
        Ok(prompt) => prompt,
        Err(e) => {
            core.concierge.give_back_task_wake(at);
            return Err(e);
        }
    };
    loop {
        let fallback = agent.fallback.take();
        let (harness, model) = (agent.harness, agent.model.clone());
        let end = core
            .engine
            .run_concierge(ConciergeRun {
                wake: wake.to_owned(),
                agent,
                prompt: prompt.clone(),
                max_duration: WAKE_MAX,
                max_wait: Some(SLOT_WAIT),
                work: ConciergeWork::Task(task.to_string()),
            })
            .await;
        let session = WakeSession {
            wake,
            task: Some(task),
            harness,
            model,
        };
        core.concierge
            .session_ended(&session, end.session, core.now());
        match (end.outcome, fallback) {
            (ConciergeOutcome::Finished, _) => return Ok(()),
            // The other agent starts over: only if nothing was sent yet.
            (ConciergeOutcome::Quota, Some(other))
                if !core.engine.quota_paused(other.harness) && actions(core, task) == 0 =>
            {
                agent = *other;
            }
            (ConciergeOutcome::Busy, _) => return Err("no free slot".to_owned()),
            (ConciergeOutcome::Timeout, _) => return Err("too long".to_owned()),
            (ConciergeOutcome::Quota, _) => return Err("quota exhausted".to_owned()),
            (ConciergeOutcome::HarnessError(message), _) => return Err(message),
        }
    }
}

/// Writes the message of the wake-up, and journals that it starts.
async fn prepare(
    core: &Arc<Core>,
    task: &TaskId,
    wake: &str,
    seen: Option<Timestamp>,
    agent: &ResolvedAgent,
) -> Result<String, String> {
    let prompt = {
        let (core, task) = (Arc::clone(core), task.clone());
        tokio::task::spawn_blocking(move || prompt(&core, &task, seen))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.message)?
    };
    let event = ConciergeEvent::TaskWake {
        wake: wake.to_owned(),
        task: task.clone(),
        harness: agent.harness,
        model: agent.model.clone(),
        reasons: reasons(core, task),
        prompt_chars: u64::try_from(prompt.chars().count()).ok(),
    };
    core.concierge
        .append_task_wake(event, core.now())
        .map_err(|e| e.to_string())?;
    Ok(prompt)
}

/// What the running wake-up is for, each reason once.
fn reasons(core: &Core, task: &TaskId) -> Vec<WakeReason> {
    let desks = lock(&core.desks.desks);
    let news = desks.get(task).and_then(|d| d.wake.as_ref());
    let reasons = news.into_iter().flat_map(|w| &w.news).map(|n| match n {
        News::Message { .. } => WakeReason::Message,
        News::Question(_) => WakeReason::Question,
        News::Stuck { .. } => WakeReason::Stuck,
    });
    reasons
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn actions(core: &Core, task: &TaskId) -> u32 {
    let desks = lock(&core.desks.desks);
    let wake = desks.get(task).and_then(|d| d.wake.as_ref());
    wake.map_or(0, |w| w.actions)
}

/// What the concierge left goes where it would have gone without it.
fn finish(core: &Core, task: &TaskId) {
    let Some(wake) = lock(&core.desks.desks)
        .get_mut(task)
        .and_then(|d| d.wake.take())
    else {
        return;
    };
    let left: Vec<RequestId> = wake.labels.into_values().collect();
    release(core, task, &left);
    // No agent takes anything any more: the messages come back with the next start.
    if core.is_stopping() {
        return;
    }
    // One by one: a message no agent takes does not hold back the others.
    for message in wake.messages.left() {
        let board = core.board();
        let to = board.tasks.get(task).and_then(|r| recipient(core, r));
        let sent = to.is_some_and(|to| {
            let sent = hand_over(
                core,
                &to,
                message.text.clone(),
                message.at,
                message.device.clone(),
            );
            if let Err(e) = &sent {
                tracing::warn!(%task, message = %message.id, error = %e.message, "cannot hand over a message to the task");
            }
            sent.is_ok()
        });
        if sent {
            settle(core, task, message.id);
            continue;
        }
        let about = [("message", excerpt(&message.text, NOTICE_CHARS))];
        let locale = core.concierge.language();
        let text = honeypot_i18n::translate_in(&locale, "concierge.task.nobody", &about);
        match say(core, task, text) {
            Ok(()) => settle(core, task, message.id),
            Err(e) => {
                tracing::warn!(%task, message = %message.id, error = %e.message, "cannot write in the thread of a task");
            }
        }
    }
}

pub(super) fn say(core: &Core, task: &TaskId, text: String) -> Result<(), ApiError> {
    let event = TaskEvent::MessagePosted {
        id: honeypot_engine::messages::new_message_id(),
        by: Actor::Concierge,
        text,
        to_sort: false,
    };
    core.append_task(task, event).map(|_| ())
}

/// Writes down that a message of the human needs nothing more. Without this line it would only
/// go out once more after a restart.
pub(super) fn settle(core: &Core, task: &TaskId, id: String) {
    if let Err(e) = core.append_task(task, TaskEvent::MessageSettled { id }) {
        tracing::warn!(%task, error = %e.message, "cannot write that a message is settled");
    }
}
