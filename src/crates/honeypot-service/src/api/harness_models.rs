//! `GET /harnesses/{harness}/models`: the models a harness offers on this machine. The CLI itself is
//! asked, never an LLM. An answer is kept for a while: the harness takes seconds to start.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::Path;
use honeypot_core::HarnessKind;
use honeypot_core::models::HarnessModels;
use honeypot_harness::models;
use serde_json::Value;

use crate::error::{ApiError, ApiResult};

const FRESH: Duration = Duration::from_secs(10 * 60);

type Known = HashMap<HarnessKind, (Instant, HarnessModels)>;

fn known() -> &'static Mutex<Known> {
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    KNOWN.get_or_init(Default::default)
}

pub async fn list(Path(harness): Path<String>) -> ApiResult<Json<HarnessModels>> {
    let kind: HarnessKind = serde_json::from_value(Value::String(harness.clone()))
        .map_err(|_| ApiError::not_found("unknown_harness", format!("no harness {harness:?}")))?;
    let fresh = {
        let known = known().lock().unwrap_or_else(PoisonError::into_inner);
        let last = known.get(&kind);
        last.filter(|(at, _)| at.elapsed() < FRESH)
            .map(|(_, list)| list.clone())
    };
    if let Some(list) = fresh {
        return Ok(Json(list));
    }
    let list = models::list(kind).await.map_err(|error| {
        tracing::info!(harness = %kind, %error, "no list of models");
        ApiError::not_found("unknown_models", format!("no list of models for {kind}"))
    })?;
    let mut known = known().lock().unwrap_or_else(PoisonError::into_inner);
    known.insert(kind, (Instant::now(), list.clone()));
    Ok(Json(list))
}
