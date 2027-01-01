//! The code of a task and its ways out, part of the closed list of `routes.rs` and behind the same
//! door.

use axum::Json;
use axum::Router;
use axum::routing::{get, post};
use serde_json::Value;

use crate::caller::{Caller, Keyed, Names};
use crate::dto::{BranchesView, LeaveBody};
use crate::refusal::Answer;
use crate::routes::Phone;
use crate::views::delivery;

pub(crate) fn routes() -> Router<Phone> {
    Router::new()
        .route("/api/tasks/{id}/branches", get(branches))
        .route("/api/tasks/{id}/leave", post(leave))
}

async fn branches(caller: Caller, Names([id]): Names<1>) -> Answer<Json<BranchesView>> {
    let id = id.as_str().into();
    (caller.ask(move |pc| delivery::branches(pc, &id)).await).map(Json)
}

async fn leave(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<LeaveBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("leave {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| {
            delivery::leave(pc, &id, body)
        })
        .await
        .map(Json)
}
