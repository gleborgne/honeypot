//! `/accounts`: the accounts of the harnesses and what is left of them (spec §14).

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use honeypot_core::accounts::AccountsView;
use serde::Deserialize;

use super::ApiJson;
use crate::AppState;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/accounts", get(list))
        .route("/accounts/refresh", post(refresh))
        .route("/accounts/warnings/close", post(close_warnings))
}

async fn list(State(state): State<AppState>) -> Json<AccountsView> {
    Json(state.core.accounts_view())
}

/// Asks every harness for its limits. The answers come with `accounts_changed` frames.
async fn refresh(State(state): State<AppState>) -> (StatusCode, Json<AccountsView>) {
    state.core.refresh_limits();
    (StatusCode::ACCEPTED, Json(state.core.accounts_view()))
}

#[derive(Deserialize)]
struct CloseBody {
    quota: String,
    /// The windows whose warning was shown (`LimitReading::period`).
    periods: Vec<String>,
}

/// The warning of these windows does not come back before their reset.
async fn close_warnings(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<CloseBody>,
) -> Json<AccountsView> {
    state.core.close_limit_warnings(&body.quota, &body.periods);
    Json(state.core.accounts_view())
}
