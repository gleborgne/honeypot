//! `/mobile`: what the desktop app sets for the phones. The phones themselves never come here
//! (see [`crate::mobile`]).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use honeypot_core::mobile::{MobileChange, MobilePairing, MobilePairingRequest, MobileStatus};

use super::{ApiJson, settings};
use crate::AppState;
use crate::error::ApiResult;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mobile", get(status).put(change))
        .route("/mobile/pairing", post(open_pairing).delete(close_pairing))
        .route("/mobile/devices/{device}", delete(revoke))
}

async fn status(State(state): State<AppState>) -> ApiResult<Json<MobileStatus>> {
    state.phones.status().await.map(Json)
}

async fn change(
    State(state): State<AppState>,
    ApiJson(change): ApiJson<MobileChange>,
) -> ApiResult<Json<MobileStatus>> {
    settings::change_mobile(&state.core, change)?;
    // Goes on even if the app stops waiting: the settings are written.
    let phones = std::sync::Arc::clone(&state.phones);
    tokio::spawn(async move { phones.apply().await })
        .await
        .map_err(crate::error::ApiError::internal)?
        .map(Json)
}

async fn open_pairing(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<MobilePairingRequest>,
) -> ApiResult<Json<MobilePairing>> {
    state.phones.open_pairing(body.channel).await.map(Json)
}

async fn close_pairing(State(state): State<AppState>) -> StatusCode {
    state.phones.close_pairing().await;
    StatusCode::NO_CONTENT
}

async fn revoke(
    State(state): State<AppState>,
    Path(device): Path<String>,
) -> ApiResult<StatusCode> {
    state.phones.revoke(&device).await?;
    Ok(StatusCode::NO_CONTENT)
}
