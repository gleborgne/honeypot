//! The routes of the projects, part of the closed list of `routes.rs` and behind the same door.

use axum::Json;
use axum::Router;
use axum::routing::{get, post};
use serde_json::Value;

use crate::caller::{Caller, Keyed, Names};
use crate::dto::{
    ChatRow, MemoryPage, PlannedPage, ProjectChangeBody, ProjectPage, ProjectRow, PullsPage,
};
use crate::refusal::Answer;
use crate::routes::Phone;
use crate::views::{chat, project_writes, projects};

pub(crate) fn routes() -> Router<Phone> {
    Router::new()
        .route("/api/projects", get(list))
        .route("/api/projects/{id}", get(view))
        .route("/api/projects/{id}/chats", get(chats))
        .route("/api/projects/{id}/memory", get(memory))
        .route("/api/projects/{id}/pulls", get(pulls))
        .route("/api/projects/{id}/planned", get(planned))
        .route("/api/projects/{id}/change", post(change))
}

async fn list(caller: Caller) -> Answer<Json<Vec<ProjectRow>>> {
    caller.ask(projects::list).await.map(Json)
}

async fn view(caller: Caller, Names([id]): Names<1>) -> Answer<Json<ProjectPage>> {
    let id = id.as_str().into();
    caller
        .ask(move |pc| projects::view(pc, &id))
        .await
        .map(Json)
}

async fn chats(caller: Caller, Names([id]): Names<1>) -> Answer<Json<Vec<ChatRow>>> {
    let id = id.as_str().into();
    caller.ask(move |pc| chat::list(pc, &id)).await.map(Json)
}

async fn memory(caller: Caller, Names([id]): Names<1>) -> Answer<Json<MemoryPage>> {
    let id = id.as_str().into();
    let memory = caller.ask(move |pc| projects::memory(pc, &id));
    memory.await.map(Json)
}

async fn pulls(caller: Caller, Names([id]): Names<1>) -> Answer<Json<PullsPage>> {
    let id = id.as_str().into();
    caller
        .ask(move |pc| projects::pulls(pc, &id))
        .await
        .map(Json)
}

async fn planned(caller: Caller, Names([id]): Names<1>) -> Answer<Json<PlannedPage>> {
    let id = id.as_str().into();
    let planned = caller.ask(move |pc| projects::planned(pc, &id));
    planned.await.map(Json)
}

async fn change(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<ProjectChangeBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("project {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| {
            project_writes::change(pc, &id, body)
        })
        .await
        .map(Json)
}
