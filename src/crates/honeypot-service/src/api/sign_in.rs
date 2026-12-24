//! `/harnesses/{quota}/sign-in`: the harnesses that sign in through HoneyPot, for each account
//! (`claude`, `claude%2Fwork`).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use super::ApiJson;
use super::accounts::quota_key;
use crate::AppState;
use crate::error::ApiResult;
use crate::sign_in::SignInStatus;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/harnesses/{quota}/sign-in",
            get(status).post(start).delete(cancel),
        )
        .route("/harnesses/{quota}/sign-in/code", post(submit_code))
}

async fn status(
    State(state): State<AppState>,
    Path(quota): Path<String>,
) -> ApiResult<Json<SignInStatus>> {
    Ok(Json(state.sign_in.status(&quota_key(&quota)?).await?))
}

async fn start(
    State(state): State<AppState>,
    Path(quota): Path<String>,
) -> ApiResult<(StatusCode, Json<SignInStatus>)> {
    let account = quota_key(&quota)?;
    state.sign_in.start(&account)?;
    let status = state.sign_in.status(&account).await?;
    Ok((StatusCode::ACCEPTED, Json(status)))
}

#[derive(Deserialize)]
struct CodeBody {
    code: String,
}

async fn submit_code(
    State(state): State<AppState>,
    Path(quota): Path<String>,
    ApiJson(body): ApiJson<CodeBody>,
) -> ApiResult<StatusCode> {
    let account = quota_key(&quota)?;
    state.sign_in.submit_code(&account, &body.code).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel(State(state): State<AppState>, Path(quota): Path<String>) -> ApiResult<StatusCode> {
    let account = quota_key(&quota)?;
    state.core.login_of(&account)?;
    state.sign_in.cancel(&account).await;
    Ok(StatusCode::NO_CONTENT)
}
