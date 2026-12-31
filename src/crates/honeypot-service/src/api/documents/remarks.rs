//! The remarks of the human on a document: written one by one while they read, sent all at once.
//!
//! Until then they are a draft: only these routes read them, no agent and no concierge does. They
//! leave in one message to the author of the document, which takes its conversation up again when
//! it has finished. Then they are gone: the message is in the conversation.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use honeypot_api::documents::{NewRemark, SendRemarks};
use honeypot_core::remark::{MAX_REMARK_CHARS, MAX_REMARK_QUOTE_CHARS, MAX_REMARKS};
use honeypot_core::{Actor, Remark, TaskId};
use serde::{Deserialize, Serialize};

use super::passage::quoted;
use super::reactions::{author_of, deliver};
use super::{ActorView, Names, clean, document, name_of, unknown_version, with_documents};
use crate::AppState;
use crate::api::private_notes::check_open;
use crate::api::{ApiJson, task_id};
use crate::core::{Core, Frame, TaskRuntime, lock};
use crate::error::{ApiError, ApiResult};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/tasks/{task}/remarks", get(list))
        .route("/tasks/{task}/remarks/{remark}", put(edit).delete(remove))
        .route("/tasks/{task}/documents/{name}/remarks", post(add))
        .route("/tasks/{task}/documents/{name}/remarks/send", post(send))
}

fn read(runtime: &TaskRuntime) -> ApiResult<Vec<Remark>> {
    honeypot_store::remarks(&runtime.folder).map_err(ApiError::internal)
}

/// Changes the remarks in one go, then tells the screens.
fn change<T>(
    core: &Core,
    task: &TaskId,
    f: impl FnOnce(&mut Vec<Remark>) -> ApiResult<T>,
) -> ApiResult<T> {
    let runtime = core.task(task)?;
    let done = {
        let _guard = lock(&runtime.documents);
        check_open(&runtime, task)?;
        let mut remarks = read(&runtime)?;
        let done = f(&mut remarks)?;
        honeypot_store::write_remarks(&runtime.folder, &remarks).map_err(ApiError::internal)?;
        done
    };
    core.publish(Frame::PrivateDraftsChanged { task: task.clone() });
    Ok(done)
}

fn position(remarks: &[Remark], id: &str) -> ApiResult<usize> {
    let at = remarks.iter().position(|r| r.id == id);
    at.ok_or_else(|| ApiError::not_found("unknown_remark", format!("no remark {id} in this task")))
}

fn invalid(message: &str) -> ApiError {
    ApiError::invalid("invalid_remark", message)
}

/// The words of a remark, without the space around.
fn words(text: String) -> ApiResult<String> {
    let text = clean(Some(text)).ok_or_else(|| invalid("write the remark"))?;
    match text.chars().count() > MAX_REMARK_CHARS {
        true => Err(invalid("the text is too long")),
        false => Ok(text),
    }
}

/// `GET /tasks/{t}/remarks`: those of all its documents, oldest first.
async fn list(
    State(state): State<AppState>,
    Path(task): Path<String>,
) -> ApiResult<Json<Vec<Remark>>> {
    let runtime = state.core.task(&task_id(task))?;
    let _guard = lock(&runtime.documents);
    read(&runtime).map(Json)
}

/// `POST /tasks/{t}/documents/{name}/remarks`. No agent hears of it.
async fn add(
    State(state): State<AppState>,
    Path((task, name)): Path<(String, String)>,
    ApiJson(body): ApiJson<NewRemark>,
) -> ApiResult<(StatusCode, Json<Remark>)> {
    let core = &state.core;
    let task = task_id(task);
    let text = words(body.text)?;
    let quote = body.quote.trim();
    if quote.is_empty() {
        return Err(invalid("select a passage"));
    }
    let placed: usize = body.places.iter().map(|p| p.text.chars().count()).sum();
    if quote.chars().count().max(placed) > MAX_REMARK_QUOTE_CHARS {
        return Err(invalid("the passage is too long"));
    }
    let name = with_documents(core, &task, |_, state| {
        let name = name_of(&name)?;
        let last = document(state, &name)?.version;
        match (1..=last).contains(&body.version) {
            true => Ok(name),
            false => Err(unknown_version(&name, body.version)),
        }
    })?;
    let remark = Remark {
        id: uuid::Uuid::now_v7().simple().to_string(),
        at: core.now(),
        text,
        document: name,
        version: body.version,
        quote: quote.to_owned(),
        places: body.places,
    };
    let added = change(core, &task, |remarks| {
        if remarks.len() >= MAX_REMARKS {
            return Err(ApiError::conflict(
                "too_many_remarks",
                format!("{MAX_REMARKS} remarks at most: send or remove some first"),
            ));
        }
        remarks.push(remark.clone());
        Ok(remark)
    })?;
    Ok((StatusCode::CREATED, Json(added)))
}

#[derive(Deserialize)]
struct Edited {
    text: String,
}

/// `PUT /tasks/{t}/remarks/{id}`.
async fn edit(
    State(state): State<AppState>,
    Path((task, id)): Path<(String, String)>,
    ApiJson(body): ApiJson<Edited>,
) -> ApiResult<Json<Remark>> {
    let text = words(body.text)?;
    let edited = change(&state.core, &task_id(task), |remarks| {
        let at = position(remarks, &id)?;
        remarks[at].text = text;
        Ok(remarks[at].clone())
    });
    edited.map(Json)
}

/// `DELETE /tasks/{t}/remarks/{id}`.
async fn remove(
    State(state): State<AppState>,
    Path((task, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    change(&state.core, &task_id(task), |remarks| {
        let at = position(remarks, &id)?;
        remarks.remove(at);
        Ok(())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
struct Sent {
    /// The agent that gets them.
    to: ActorView,
}

/// `POST /tasks/{t}/documents/{name}/remarks/send`, with the remarks the human saw.
async fn send(
    State(state): State<AppState>,
    Path((task, name)): Path<(String, String)>,
    ApiJson(body): ApiJson<SendRemarks>,
) -> ApiResult<Json<Sent>> {
    let core = Arc::clone(&state.core);
    // Waking the author up may take minutes. A client that gives up must not leave the remarks
    // there once the message left.
    let sending = tokio::spawn(async move { leave(&core, &task_id(task), &name, body).await });
    sending.await.map_err(ApiError::internal)?.map(Json)
}

async fn leave(core: &Core, task: &TaskId, name: &str, body: SendRemarks) -> ApiResult<Sent> {
    let message = clean(body.message);
    if (message.as_ref()).is_some_and(|text| text.chars().count() > MAX_REMARK_CHARS) {
        return Err(invalid("the text is too long"));
    }
    let runtime = core.task(task)?;
    // Pressed twice, they leave once: the second one no longer finds them.
    let _sending = runtime.remarks.lock().await;
    let (name, author) = with_documents(core, task, |_, state| {
        let name = name_of(name)?;
        let last = document(state, &name)?.version;
        Ok((name.clone(), author_of(state, &name, last)))
    })?;
    let remarks: Vec<Remark> = {
        let _guard = lock(&runtime.documents);
        let mut kept = read(&runtime)?;
        kept.retain(|r| r.document == name && body.ids.contains(&r.id));
        kept
    };
    if body.ids.is_empty() {
        return Err(invalid("no remark to send"));
    }
    if remarks.len() != body.ids.len() {
        return Err(ApiError::conflict(
            "remarks_changed",
            "some of these remarks were sent or removed: read them again",
        ));
    }
    // In the order the human reads them.
    let place = |r: &Remark| body.ids.iter().position(|id| *id == r.id);
    let mut remarks = remarks;
    remarks.sort_by_key(place);
    let text = in_one_message(&name, message.as_deref(), &remarks);
    let (to, _) = deliver(core, task, author, text).await?;
    let gone = change(core, task, |kept| {
        // One changed meanwhile did not leave with its new words: it stays.
        kept.retain(|r| !remarks.contains(r));
        Ok(())
    });
    if let Err(e) = gone {
        tracing::error!(task = %task, error = %e.message, "remarks that were sent stay");
    }
    Ok(Sent {
        to: Names::new(core).view(&Actor::Agent(to)),
    })
}

/// What the author reads, and the human in the conversation.
fn in_one_message(name: &str, message: Option<&str>, remarks: &[Remark]) -> String {
    let mut text = match remarks.len() {
        1 => format!("One remark on the document `{name}`. Take it into account and answer it."),
        n => format!(
            "{n} remarks on the document `{name}`. Take them all into account and answer each one."
        ),
    };
    if let Some(message) = message {
        text.push_str(&format!("\n\n{message}"));
    }
    for (ix, remark) in remarks.iter().enumerate() {
        text.push_str(&format!(
            "\n\n**{}.** Version {}:\n\n{}\n\n{}",
            ix + 1,
            remark.version,
            quoted(&remark.quote),
            remark.text
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remark(quote: &str, text: &str) -> Remark {
        Remark {
            id: text.into(),
            at: "2026-12-31T08:00:00Z".parse().unwrap(),
            text: text.into(),
            document: "audit".into(),
            version: 2,
            quote: quote.into(),
            places: Vec::new(),
        }
    }

    #[test]
    fn all_the_remarks_are_in_one_message_with_their_passages() {
        let remarks = [
            remark("The cache\nis full.", "Which one?"),
            remark("Later", "Now."),
        ];
        assert_eq!(
            in_one_message("audit", Some("Good work."), &remarks),
            "2 remarks on the document `audit`. Take them all into account and answer each one.\
             \n\nGood work.\
             \n\n**1.** Version 2:\n\n> The cache\n> is full.\n\nWhich one?\
             \n\n**2.** Version 2:\n\n> Later\n\nNow."
        );
        let one = in_one_message("audit", None, &remarks[..1]);
        assert!(one.starts_with("One remark on the document `audit`."));
    }
}
