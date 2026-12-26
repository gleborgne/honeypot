//! The routes of the points, part of the closed list of `routes.rs` and behind the same door.

use axum::Json;
use axum::Router;
use axum::http::StatusCode;
use axum::routing::{get, post};
use serde_json::Value;

use crate::caller::{Body, Caller, Keyed, Names};
use crate::dto::{
    ActPointBody, EditPointBody, JudgePointBody, NewPointBody, PointBandAnswer, PointBandBody,
    PointPageView, PointUndoCall, PointsToTaskBody, PointsView, SendPointsBody, SharePointBody,
    ToCheckView,
};
use crate::refusal::{Answer, Refusal};
use crate::routes::Phone;
use crate::views::{points, points_writes as writes};

pub(crate) fn routes() -> Router<Phone> {
    Router::new()
        .route("/api/points", get(to_check))
        .route("/api/tasks/{id}/points/undo", post(undo))
        .route("/api/tasks/{id}/points/send", post(send))
        .route("/api/tasks/{id}/points/task", post(to_task))
        .route("/api/tasks/{id}/points/band", post(band))
        .route("/api/tasks/{id}/points/{point}", get(page))
        .route("/api/tasks/{id}/points/{point}/act", post(act))
        .route("/api/tasks/{id}/points/{point}/edit", post(edit))
        .route("/api/tasks/{id}/private-points/{point}", get(private_page))
        .route(
            "/api/tasks/{id}/private-points/{point}/share",
            post(share_private),
        )
        .route(
            "/api/tasks/{id}/private-points/{point}/edit",
            post(edit_private),
        )
        .route(
            "/api/tasks/{id}/private-points/{point}/delete",
            post(delete_private),
        )
}

/// Those a note with its photos goes by: the body is as large as that of a message.
pub(crate) fn with_pictures() -> Router<Phone> {
    Router::new()
        .route("/api/tasks/{id}/points", get(list).post(note))
        .route("/api/tasks/{id}/points/{point}/judge", post(judge))
}

/// The number of a point, as the address writes it.
fn point_of(written: &str) -> Answer<u64> {
    written.parse().map_err(|_| Refusal::not_found())
}

async fn to_check(caller: Caller) -> Answer<Json<ToCheckView>> {
    caller.ask(points::to_check).await.map(Json)
}

async fn list(caller: Caller, Names([id]): Names<1>) -> Answer<Json<PointsView>> {
    let id = id.as_str().into();
    caller.ask(move |pc| points::list(pc, &id)).await.map(Json)
}

async fn page(caller: Caller, Names([id, point]): Names<2>) -> Answer<Json<PointPageView>> {
    let (id, point) = (id.as_str().into(), point_of(&point)?);
    let view = caller.ask(move |pc| points::page(pc, &id, point));
    view.await.map(Json)
}

async fn private_page(caller: Caller, Names([id, point]): Names<2>) -> Answer<Json<PointPageView>> {
    let id = id.as_str().into();
    let view = caller.ask(move |pc| points::private_page(pc, &id, &point));
    view.await.map(Json)
}

/// Changes nothing. In a body: as many points as there are, which an address could not hold.
async fn band(
    caller: Caller,
    Names([id]): Names<1>,
    Body(body): Body<PointBandBody>,
) -> Answer<Json<PointBandAnswer>> {
    let id = id.as_str().into();
    let band = caller.ask(move |pc| points::band(pc, &id, &body.ids));
    band.await.map(Json)
}

async fn note(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<NewPointBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("note {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| writes::note(pc, &id, body))
        .await
        .map(Json)
}

async fn judge(
    caller: Caller,
    Names([id, point]): Names<2>,
    Keyed { body, print }: Keyed<JudgePointBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("judge {id} {point}"), body.key.clone());
    let (id, point) = (id.as_str().into(), point_of(&point)?);
    caller
        .act_once(&what, &print, &key, move |pc| {
            writes::judge(pc, &id, point, body)
        })
        .await
        .map(Json)
}

async fn act(
    caller: Caller,
    Names([id, point]): Names<2>,
    Keyed { body, print }: Keyed<ActPointBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("act {id} {point}"), body.key.clone());
    let (id, point) = (id.as_str().into(), point_of(&point)?);
    caller
        .act_once(&what, &print, &key, move |pc| {
            writes::act(pc, &id, point, body)
        })
        .await
        .map(Json)
}

async fn edit(
    caller: Caller,
    Names([id, point]): Names<2>,
    Body(body): Body<EditPointBody>,
) -> Answer<StatusCode> {
    let (id, point) = (id.as_str().into(), point_of(&point)?);
    caller
        .act(move |pc| writes::edit(pc, &id, point, body))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn edit_private(
    caller: Caller,
    Names([id, point]): Names<2>,
    Body(body): Body<EditPointBody>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller
        .act(move |pc| writes::edit_private(pc, &id, &point, body))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn share_private(
    caller: Caller,
    Names([id, point]): Names<2>,
    Keyed { body, print }: Keyed<SharePointBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("share {id} {point}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| {
            writes::share_private(pc, &id, &point)
        })
        .await
        .map(Json)
}

async fn delete_private(
    caller: Caller,
    Names([id, point]): Names<2>,
    Body(_): Body<Value>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller
        .act(move |pc| writes::delete_private(pc, &id, &point))
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn undo(
    caller: Caller,
    Names([id]): Names<1>,
    Body(call): Body<PointUndoCall>,
) -> Answer<StatusCode> {
    let id = id.as_str().into();
    caller.act(move |pc| writes::undo(pc, &id, call)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn send(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<SendPointsBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("send points {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| writes::send(pc, &id, &body))
        .await
        .map(Json)
}

async fn to_task(
    caller: Caller,
    Names([id]): Names<1>,
    Keyed { body, print }: Keyed<PointsToTaskBody>,
) -> Answer<Json<Value>> {
    let (what, key) = (format!("points to task {id}"), body.key.clone());
    let id = id.as_str().into();
    caller
        .act_once(&what, &print, &key, move |pc| {
            writes::to_task(pc, &id, &body)
        })
        .await
        .map(Json)
}
