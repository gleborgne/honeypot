//! Several answers of the human, sent at once: one message, and an agent that reads it.
//!
//! An answer given alone waits for an agent that works. Here the human says "go": when nobody
//! works, the author of the document takes its conversation up again.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use honeypot_api::documents::SendAnswers;
use honeypot_core::answered::DeviceRef;
use honeypot_core::{AgentRef, TaskId};
use honeypot_harness::UserMessage;
use serde::Deserialize;

use super::answers::{
    AnswerBody, Carried, answers, check, give, is_unsettled, message_of, note_sent, spread, words,
};
use super::reactions::author_of;
use super::{name_of, with_documents};
use crate::AppState;
use crate::api::afterword::{last_in_charge, write_holding};
use crate::api::thread::recipient;
use crate::api::{ApiJson, task_id};
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

#[derive(Deserialize)]
pub struct Body {
    #[serde(flatten)]
    send: SendAnswers,
    /// The paired phone they come from.
    #[serde(default)]
    device: Option<DeviceRef>,
}

/// `POST /tasks/{t}/answers`. Without any answer: sends those that were kept. The same call again
/// sends nothing twice.
pub async fn post(
    State(state): State<AppState>,
    Path(task): Path<String>,
    ApiJson(body): ApiJson<Body>,
) -> ApiResult<StatusCode> {
    let core = Arc::clone(&state.core);
    // Waking an agent up may take minutes. A client that gives up must not stop it half way.
    let sending = tokio::spawn(async move { send(&core, &task_id(task), body).await });
    sending.await.map_err(ApiError::internal)??;
    Ok(StatusCode::NO_CONTENT)
}

async fn send(core: &Arc<Core>, task: &TaskId, body: Body) -> ApiResult<()> {
    let runtime = core.task(task)?;
    let _gate = runtime.gate.lock().await;
    apart(core, task, move |core, task| give_all(core, task, body)).await?;
    while let Some((to, group)) = apart(core, task, kept).await? {
        let message = UserMessage::text(message_of(&group));
        let sent = write_holding(core, &to.execution, &to.agent, message, false).await?;
        note_sent(core, task, &to, &sent, &group)?;
        // It may be the one that takes the others.
        apart(core, task, |core, task| {
            spread(core, task);
            Ok(())
        })
        .await?;
    }
    Ok(())
}

/// `work` reads the journals of the runs.
async fn apart<T: Send + 'static>(
    core: &Arc<Core>,
    task: &TaskId,
    work: impl FnOnce(&Core, &TaskId) -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    let (core, task) = (Arc::clone(core), task.clone());
    let done = tokio::task::spawn_blocking(move || work(&core, &task));
    done.await.map_err(ApiError::internal)?
}

fn give_all(core: &Core, task: &TaskId, body: Body) -> ApiResult<()> {
    let mut all = Vec::new();
    for given in body.send.answers {
        let answer = AnswerBody {
            option: given.option,
            text: given.text,
            mark: given.mark,
            device: body.device.clone(),
        };
        all.push((name_of(&given.document)?, given.question, answer));
    }
    // One that is refused holds the others back: the human looks at it, then sends them all.
    with_documents(core, task, |_, state| {
        for (name, question, answer) in &all {
            check(state, name, question, answer.clone())?;
        }
        Ok(())
    })?;
    let mut given = all
        .into_iter()
        .map(|(name, question, answer)| give(core, task, &name, &question, answer));
    let given = given.try_for_each(|given| given);
    spread(core, task);
    given
}

/// The answers no agent has and none at work can take, for the first agent to wake up.
fn kept(core: &Core, task: &TaskId) -> ApiResult<Option<(AgentRef, Vec<Carried>)>> {
    let state = core.task(task)?.state();
    let Some(record) = &state.record else {
        return Ok(None);
    };
    let nobody = recipient(core, record).or_else(|| last_in_charge(core, record));
    let mut found: Option<(AgentRef, Vec<Carried>)> = None;
    for (name, _, asked, answer) in answers(&state).filter(|(.., a)| is_unsettled(a)) {
        // In the mailbox of an agent: that one reads it when it comes back.
        if answer.sent.as_ref().is_some_and(|sent| !sent.moving) {
            continue;
        }
        let Some(text) = words(name, asked) else {
            continue;
        };
        let to = author_of(&state, name, asked.version)
            .or_else(|| nobody.clone())
            .ok_or_else(|| {
                ApiError::conflict("nobody_to_write_to", "no agent worked on the task")
            })?;
        let carried = (name.clone(), asked.question.id.clone(), text);
        match &mut found {
            None => found = Some((to, vec![carried])),
            Some((first, group)) if *first == to => group.push(carried),
            Some(_) => {}
        }
    }
    Ok(found)
}
