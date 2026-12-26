//! The routes of the team of a task, part of the closed list of `routes.rs` and behind the same
//! door.

use axum::Json;
use axum::Router;
use axum::routing::{get, post};
use serde_json::Value;

use crate::caller::{Caller, Keyed, Names};
use crate::dto::{
    AnswerTeamBody, ChooseForAgentBody, SettleVersionsBody, TeamPageView, VersionsPageView,
};
use crate::refusal::Answer;
use crate::routes::Phone;
use crate::views::team;

pub(crate) fn routes() -> Router<Phone> {
    Router::new()
        .route("/api/tasks/{id}/team", get(view).post(answer))
        .route("/api/tasks/{id}/team/requests/{which}", get(view_of))
        .route("/api/tasks/{id}/team/agents/{agent}", post(choose))
        .route(
            "/api/tasks/{id}/versions/{which}",
            get(versions).post(settle),
        )
}

async fn view(caller: Caller, Names([id]): Names<1>) -> Answer<Json<TeamPageView>> {
    let id = id.as_str().into();
    let view = caller.ask(move |pc| team::view(pc, &id));
    view.await.map(Json)
}

async fn view_of(caller: Caller, Names([id, which]): Names<2>) -> Answer<Json<TeamPageView>> {
    let id = id.as_str().into();
    let view = caller.ask(move |pc| team::view_of(pc, &id, &which));
    view.await.map(Json)
}

async fn versions(caller: Caller, Names([id, which]): Names<2>) -> Answer<Json<VersionsPageView>> {
    let id = id.as_str().into();
    let versions = caller.ask(move |pc| team::versions(pc, &id, &which));
    versions.await.map(Json)
}

async fn answer(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<AnswerTeamBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("team {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| team::answer(pc, &id, &body))
        .await
        .map(Json)
}

async fn choose(
    caller: Caller,
    Names([id, agent]): Names<2>,
    Keyed { body, print }: Keyed<ChooseForAgentBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("team {id} agent {agent}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| {
            team::choose(pc, &id, &agent, &body)
        })
        .await
        .map(Json)
}

async fn settle(
    caller: Caller,
    Names([id, which]): Names<2>,
    Keyed { body, print }: Keyed<SettleVersionsBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("team {id} versions {which}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| {
            team::settle(pc, &id, &which, &body)
        })
        .await
        .map(Json)
}
