//! `/harnesses/{harness}/sign-in`: only Claude Code signs in through HoneyPot.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use honeypot_core::HarnessKind;
use serde::Deserialize;

use super::ApiJson;
use crate::AppState;
use crate::error::{ApiError, ApiResult};
use crate::sign_in::SignInStatus;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/harnesses/{quota}/sign-in",
            get(status).post(start).delete(cancel),
        )
        .route("/harnesses/{quota}/sign-in/code", post(submit_code))
}

fn check(harness: String) -> ApiResult<()> {
    match serde_json::from_value(serde_json::Value::String(harness.clone())) {
        Ok(HarnessKind::Claude) => Ok(()),
        Ok(_) => Err(ApiError::invalid(
            "sign_in_unsupported",
            format!("{harness} has its own sign-in"),
        )),
        Err(_) => Err(ApiError::not_found(
            "unknown_harness",
            format!("no harness {harness:?}"),
        )),
    }
}

async fn status(
    State(state): State<AppState>,
    Path(harness): Path<String>,
) -> ApiResult<Json<SignInStatus>> {
    check(harness)?;
    Ok(Json(state.sign_in.status().await))
}

async fn start(
    State(state): State<AppState>,
    Path(harness): Path<String>,
) -> ApiResult<(StatusCode, Json<SignInStatus>)> {
    check(harness)?;
    state.sign_in.start()?;
    Ok((StatusCode::ACCEPTED, Json(state.sign_in.status().await)))
}

#[derive(Deserialize)]
struct CodeBody {
    code: String,
}

async fn submit_code(
    State(state): State<AppState>,
    Path(harness): Path<String>,
    ApiJson(body): ApiJson<CodeBody>,
) -> ApiResult<StatusCode> {
    check(harness)?;
    state.sign_in.submit_code(&body.code).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel(
    State(state): State<AppState>,
    Path(harness): Path<String>,
) -> ApiResult<StatusCode> {
    check(harness)?;
    state.sign_in.cancel().await;
    Ok(StatusCode::NO_CONTENT)
}
