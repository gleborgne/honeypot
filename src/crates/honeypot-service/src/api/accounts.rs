//! `/accounts`: the accounts of the harnesses and what is left of them (spec §14).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use honeypot_core::HarnessKind;
use honeypot_core::accounts::AccountsView;
use honeypot_engine::scheduler::QuotaKey;
use honeypot_store::parse_quota_key;
use serde::{Deserialize, Serialize};

use super::ApiJson;
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/accounts", get(list))
        .route("/accounts/refresh", post(refresh))
        .route("/accounts/warnings/close", post(close_warnings))
        .route("/accounts/{quota}", patch(rename).delete(remove))
        .route("/accounts/{quota}/default", post(set_default))
        .route("/accounts/{quota}/move", post(shift))
        .route("/accounts/{quota}/sign-out", post(sign_out))
        .route("/harnesses/{quota}/accounts", post(add))
        .route("/harnesses/{quota}/auto-switch", put(set_auto_switch))
}

/// The account a quota names: `claude`, `claude/work`.
pub(super) fn quota_key(quota: &str) -> ApiResult<QuotaKey> {
    let (harness, account) = parse_quota_key(quota)
        .ok_or_else(|| ApiError::not_found("unknown_harness", format!("no harness {quota:?}")))?;
    Ok(QuotaKey { harness, account })
}

/// [`quota_key`], for an account that exists.
pub(super) fn known_account(core: &Core, quota: &str) -> ApiResult<QuotaKey> {
    let key = quota_key(quota)?;
    if core.knows_account(&key) {
        return Ok(key);
    }
    Err(ApiError::not_found(
        "unknown_account",
        format!("no account {quota}"),
    ))
}

fn harness_of(quota: &str) -> ApiResult<HarnessKind> {
    Ok(quota_key(quota)?.harness)
}

type Changed = ApiResult<Json<AccountsView>>;

fn view(state: &AppState) -> Json<AccountsView> {
    Json(state.core.accounts_view())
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

#[derive(Deserialize)]
struct NameBody {
    name: String,
}

#[derive(Serialize)]
struct Added {
    /// What names the new account from now on.
    quota: String,
}

/// Adds an account to a harness. The person signs in to it next.
async fn add(
    State(state): State<AppState>,
    Path(harness): Path<String>,
    ApiJson(body): ApiJson<NameBody>,
) -> ApiResult<(StatusCode, Json<Added>)> {
    let key = state.core.add_account(harness_of(&harness)?, &body.name)?;
    let quota = key.to_string();
    Ok((StatusCode::CREATED, Json(Added { quota })))
}

async fn rename(
    State(state): State<AppState>,
    Path(quota): Path<String>,
    ApiJson(body): ApiJson<NameBody>,
) -> Changed {
    state.core.rename_account(&quota_key(&quota)?, &body.name)?;
    Ok(view(&state))
}

/// Signs out of an added account and forgets it. Refused while agents use it, with the list.
async fn remove(State(state): State<AppState>, Path(quota): Path<String>) -> Changed {
    let key = quota_key(&quota)?;
    state.sign_in.remove_account(&key).await?;
    Ok(view(&state))
}

/// The new agents work under this account.
async fn set_default(State(state): State<AppState>, Path(quota): Path<String>) -> Changed {
    state.core.set_default_account(&quota_key(&quota)?)?;
    Ok(view(&state))
}

#[derive(Deserialize)]
struct MoveBody {
    up: bool,
}

async fn shift(
    State(state): State<AppState>,
    Path(quota): Path<String>,
    ApiJson(body): ApiJson<MoveBody>,
) -> Changed {
    state.core.shift_account(&quota_key(&quota)?, body.up)?;
    Ok(view(&state))
}

async fn sign_out(State(state): State<AppState>, Path(quota): Path<String>) -> Changed {
    state.core.sign_out_account(&quota_key(&quota)?).await?;
    Ok(view(&state))
}

#[derive(Deserialize)]
struct AutoSwitchBody {
    on: bool,
}

/// Agents go on under the next account by themselves when theirs has nothing left.
async fn set_auto_switch(
    State(state): State<AppState>,
    Path(harness): Path<String>,
    ApiJson(body): ApiJson<AutoSwitchBody>,
) -> Changed {
    state.core.set_auto_switch(harness_of(&harness)?, body.on)?;
    Ok(view(&state))
}
