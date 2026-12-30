//! The routes of the review by an agent, part of the closed list of `routes.rs` and behind the
//! same door.

use axum::Json;
use axum::Router;
use axum::routing::{get, post};
use serde_json::Value;

use crate::caller::{Caller, Keyed, Names};
use crate::dto::{
    AgentReviewView, DecideRemarksBody, RemarkCodeView, ReviewEntryView, StartReviewBody,
    StopReviewBody,
};
use crate::refusal::Answer;
use crate::routes::Phone;
use crate::views::agent_review as review;

pub(crate) fn routes() -> Router<Phone> {
    Router::new()
        .route("/api/tasks/{id}/review", get(view).post(start))
        .route("/api/tasks/{id}/review/entry", get(entry))
        .route("/api/tasks/{id}/review/stop", post(stop))
        .route("/api/tasks/{id}/review/remarks", post(decide))
        .route("/api/tasks/{id}/review/code/{remark}", get(code))
}

async fn view(caller: Caller, Names([id]): Names<1>) -> Answer<Json<AgentReviewView>> {
    let id = id.as_str().into();
    caller.ask(move |pc| review::view(pc, &id)).await.map(Json)
}

async fn entry(caller: Caller, Names([id]): Names<1>) -> Answer<Json<Option<ReviewEntryView>>> {
    let id = id.as_str().into();
    caller.ask(move |pc| review::entry(pc, &id)).await.map(Json)
}

async fn code(caller: Caller, Names([id, remark]): Names<2>) -> Answer<Json<RemarkCodeView>> {
    let id = id.as_str().into();
    let code = caller.ask(move |pc| review::code(pc, &id, &remark));
    code.await.map(Json)
}

async fn start(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<StartReviewBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("agent review {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| review::start(pc, &id, body))
        .await
        .map(Json)
}

async fn stop(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<StopReviewBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("agent review stop {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| review::stop(pc, &id, body))
        .await
        .map(Json)
}

async fn decide(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<DecideRemarksBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("agent review remarks {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| review::decide(pc, &id, body))
        .await
        .map(Json)
}
