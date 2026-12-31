//! The routes of what starts later, part of the closed list of `routes.rs` and behind the same
//! door.

use axum::Json;
use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};

use crate::caller::{Body, Caller, Names};
use crate::dto::{PlanBody, PlanView, WaitsBody};
use crate::refusal::Answer;
use crate::routes::Phone;
use crate::views::planning;

pub(crate) fn routes() -> Router<Phone> {
    Router::new()
        .route("/api/tasks/{id}/plan", get(view).post(plan))
        .route("/api/tasks/{id}/unplan", post(unplan))
        .route("/api/tasks/{id}/waits", post(waits))
}

async fn view(caller: Caller, Names([id]): Names<1>) -> Answer<Json<PlanView>> {
    let id = id.as_str().into();
    caller
        .ask(move |pc| planning::view(pc, &id))
        .await
        .map(Json)
}

async fn plan(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<PlanBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller.act(move |pc| planning::plan(pc, &id, &body)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unplan(caller: Caller, Names([id]): Names<1>) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller.act(move |pc| planning::unplan(pc, &id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn waits(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<WaitsBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller
        .act(move |pc| planning::waits(pc, &id, &body))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
