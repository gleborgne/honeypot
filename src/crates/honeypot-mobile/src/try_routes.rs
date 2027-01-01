//! The routes of what only the human can try, part of the closed list of `routes.rs` and behind
//! the same door.

use axum::routing::{get, post};
use axum::{Json, Router};

use crate::caller::{Body, Caller, Names};
use crate::dto::{TriesView, TryAnswerBody, TryToldView};
use crate::refusal::Answer;
use crate::routes::Phone;
use crate::views::tries;

pub(crate) fn routes() -> Router<Phone> {
    Router::new().route("/api/tries", get(list)).route(
        "/api/tasks/{id}/documents/{name}/tries/{try}/answer",
        post(answer),
    )
}

async fn list(caller: Caller) -> Answer<Json<TriesView>> {
    caller.ask(tries::view).await.map(Json)
}

async fn answer(
    caller: Caller,
    Names([task, document, id]): Names<3>,
    Body(body): Body<TryAnswerBody>,
) -> Answer<Json<TryToldView>> {
    let task = task.as_str().into();
    caller
        .act(move |pc| tries::answer(pc, &task, &document, &id, body))
        .await
        .map(Json)
}
