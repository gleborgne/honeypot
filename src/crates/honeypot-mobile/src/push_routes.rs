//! The routes of the notifications, part of the closed list of `routes.rs` and behind the same
//! door. A browser only takes them over HTTPS.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::caller::{Body, Caller};
use crate::dto::{PushBody, PushKey, PushState};
use crate::push::{public_half, push_host};
use crate::push_watch;
use crate::refusal::{Answer, Refusal};
use crate::routes::Phone;

pub(crate) fn routes() -> Router<Phone> {
    Router::new()
        .route("/api/push", get(state))
        .route("/api/push/key", post(key))
        .route("/api/push/on", post(on))
        .route("/api/push/off", post(off))
}

fn encrypted(phone: &Phone) -> Answer<()> {
    if phone.door.is_secure() {
        return Ok(());
    }
    Err(Refusal::conflict("not_encrypted"))
}

async fn state(caller: Caller) -> Json<PushState> {
    let on = caller.gateway.0.devices.is_told(&caller.device.id);
    Json(PushState { on })
}

async fn key(State(phone): State<Phone>, caller: Caller) -> Answer<Json<PushKey>> {
    encrypted(&phone)?;
    let (gateway, id) = (caller.gateway.clone(), caller.device.id.clone());
    let key = caller
        .ask(move |_| {
            let kept = gateway.0.devices.push_key(&id);
            let kept = kept.map_err(|error| Refusal::internal(&error))?;
            Ok(kept.as_deref().and_then(public_half))
        })
        .await?;
    let key = key.ok_or_else(Refusal::not_found)?;
    Ok(Json(PushKey { key }))
}

async fn on(
    State(phone): State<Phone>,
    caller: Caller,
    Body(body): Body<PushBody>,
) -> Answer<StatusCode> {
    encrypted(&phone)?;
    if push_host(&body.endpoint).is_none() {
        return Err(Refusal::new(StatusCode::BAD_REQUEST, "push_unknown"));
    }
    let (gateway, id) = (caller.gateway.clone(), caller.device.id.clone());
    caller
        .ask(move |_| {
            let told = gateway.0.devices.start_push(&id, &body.endpoint);
            if !told.map_err(|error| Refusal::internal(&error))? {
                return Err(Refusal::conflict("state_changed"));
            }
            push_watch::begin(&gateway.0);
            Ok(())
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn off(caller: Caller) -> Answer<StatusCode> {
    let (gateway, id) = (caller.gateway.clone(), caller.device.id.clone());
    caller
        .ask(move |_| {
            let stopped = gateway.0.devices.stop_push(&id, None);
            stopped.map_err(|error| Refusal::internal(&error))
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
