//! One wake-up of the concierge of a task: start, run, end, and what it says.

use crate::api::{hand_over, recipient};
use crate::core::{Core, lock};
use crate::error::ApiError;
use honeypot_core::concierge::ConciergeEvent;
use honeypot_core::{Actor, RequestId, TaskEvent, TaskId};
use honeypot_engine::{ConciergeOutcome, ConciergeRun};
use jiff::Timestamp;
use std::sync::Arc;

use super::{News, SLOT_WAIT, WAKE_MAX, WAKE_PREFIX, Wake, agent_now, is_pending, prompt, release};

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
        desk.wake = Some(Wake {
            id: id.clone(),
            labels: questions
                .enumerate()
                .map(|(n, request)| (format!("Q{}", n + 1), request))
                .collect(),
            news,
            actions: 0,
            spoke: false,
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
    };
    core.concierge
        .append_task_wake(event, core.now())
        .map_err(|e| e.to_string())?;
    loop {
        let fallback = agent.fallback.take();
        let outcome = core
            .engine
            .run_concierge(ConciergeRun {
                wake: wake.to_owned(),
                agent,
                prompt: prompt.clone(),
                max_duration: WAKE_MAX,
                max_wait: Some(SLOT_WAIT),
                task: Some(task.to_string()),
            })
            .await;
        match (outcome, fallback) {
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
    let messages: Vec<&str> = wake
        .news
        .iter()
        .filter_map(|n| match n {
            News::Message(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    if wake.spoke || messages.is_empty() {
        return;
    }
    let text = messages.join("\n\n");
    let board = core.board();
    let to = board.tasks.get(task).and_then(|r| recipient(core, r));
    let sent = to.is_some_and(|to| match hand_over(core, &to, text) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(%task, error = %e.message, "cannot hand over a message to the task");
            false
        }
    });
    if !sent {
        let text =
            honeypot_i18n::translate_in(&core.concierge.language(), "concierge.task.nobody", &[]);
        if let Err(e) = say(core, task, text) {
            tracing::warn!(%task, error = %e.message, "cannot write in the thread of a task");
        }
    }
}

pub(super) fn say(core: &Core, task: &TaskId, text: String) -> Result<(), ApiError> {
    let event = TaskEvent::MessagePosted {
        id: honeypot_engine::messages::new_message_id(),
        by: Actor::Concierge,
        text,
    };
    core.append_task(task, event).map(|_| ())
}
