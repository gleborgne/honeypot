//! The routes of the guided review, part of the closed list of `routes.rs` and behind the same
//! door.

use axum::Json;
use axum::Router;
use axum::routing::{get, post};
use serde_json::Value;

use crate::caller::{Body, Caller, Keyed, Names};
use crate::dto::{
    DiffView, GuidedApproveBody, GuidedCorrectionsBody, GuidedDraftBody, GuidedSaved, GuidedView,
};
use crate::refusal::Answer;
use crate::routes::Phone;
use crate::views::{review, review_writes as writes};

pub(crate) fn routes() -> Router<Phone> {
    Router::new()
        .route("/api/requests/{id}/review", get(view))
        .route("/api/requests/{id}/review/diff/{what}", get(diff))
        .route("/api/requests/{id}/review/draft", post(draft))
        .route("/api/requests/{id}/review/approve", post(approve))
        .route("/api/requests/{id}/review/corrections", post(corrections))
}

async fn view(caller: Caller, Names([id]): Names<1>) -> Answer<Json<GuidedView>> {
    let id = id.as_str().into();
    caller.ask(move |pc| review::view(pc, &id)).await.map(Json)
}

async fn diff(caller: Caller, Names([id, what]): Names<2>) -> Answer<Json<DiffView>> {
    let id = id.as_str().into();
    let diff = caller.ask(move |pc| review::diff(pc, &id, &what));
    diff.await.map(Json)
}

async fn draft(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<GuidedDraftBody>,
) -> Answer<Json<GuidedSaved>> {
    let id = id.as_str().into();
    let saved = caller.act(move |pc| writes::draft(pc, &id, body));
    saved.await.map(Json)
}

async fn approve(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<GuidedApproveBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("review approve {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| {
            writes::approve(pc, &id, body)
        })
        .await
        .map(Json)
}

async fn corrections(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<GuidedCorrectionsBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("review corrections {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| {
            writes::corrections(pc, &id, body)
        })
        .await
        .map(Json)
}
