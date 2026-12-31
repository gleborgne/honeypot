//! The routes that correct the logbook of a task, part of the closed list of `routes.rs` and
//! behind the same door.

use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::caller::{Body, Caller, Names};
use crate::dto::{NoteBody, NoteDraftView, RedoBody};
use crate::refusal::Answer;
use crate::routes::Phone;
use crate::views::logbook_edit;

pub(crate) fn routes() -> Router<Phone> {
    Router::new()
        .route("/api/tasks/{id}/logbook/{batch}", get(draft).post(write))
        .route("/api/tasks/{id}/logbook/{batch}/redo", post(redo))
}

async fn draft(caller: Caller, Names([id, batch]): Names<2>) -> Answer<Json<NoteDraftView>> {
    let (id, batch) = (id.as_str().into(), batch.into());
    caller
        .ask(move |pc| logbook_edit::draft(pc, &id, &batch))
        .await
        .map(Json)
}

async fn write(
    caller: Caller,
    Names([id, batch]): Names<2>,
    Body(body): Body<NoteBody>,
) -> Answer<StatusCode> {
    let (id, batch) = (id.as_str().into(), batch.into());
    caller
        .act(move |pc| logbook_edit::write(pc, &id, &batch, body))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn redo(
    caller: Caller,
    Names([id, batch]): Names<2>,
    Body(body): Body<RedoBody>,
) -> Answer<StatusCode> {
    let (id, batch) = (id.as_str().into(), batch.into());
    caller
        .act(move |pc| logbook_edit::redo(pc, &id, &batch, body.erase))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
