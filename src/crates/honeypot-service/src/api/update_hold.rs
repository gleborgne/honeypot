//! Holding the work for an update of HoneyPot (`/update-hold`), see [`crate::update_hold`].

use axum::Json;
use axum::extract::State;
use serde::Deserialize;

use super::ApiJson;
use crate::AppState;
use crate::update_hold::{HoldView, hold as hold_core, release as release_core, view};

#[derive(Deserialize)]
pub struct HoldBody {
    /// The runs go on by themselves after the restart.
    resume: bool,
}

/// `GET /update-hold`: who still works, and what the last update did.
pub async fn get(State(state): State<AppState>) -> Json<HoldView> {
    Json(view(&state.core))
}

/// `POST /update-hold`: the agents end their turn, nothing new starts. Idempotent.
pub async fn hold(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<HoldBody>,
) -> Json<HoldView> {
    hold_core(&state.core, body.resume);
    Json(view(&state.core))
}

/// `DELETE /update-hold`: no update after all, the work goes on. Idempotent.
pub async fn release(State(state): State<AppState>) -> Json<HoldView> {
    release_core(&state.core);
    Json(view(&state.core))
}
