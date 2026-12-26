//! Who answered a request that no longer waits, and when. The journals know: the runs' and the
//! chats', the ones written last first.

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_core::answered::{AnsweredBy, AnsweredOutcome, AnsweredRequest, DeviceRef};
use honeypot_core::{
    Actor, EventEnvelope, ExecutionEvent, ExecutionId, HumanAnswer, PermissionDecision, RequestId,
};

use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};

/// `GET /requests/{request}/answer`.
pub async fn get(
    State(state): State<AppState>,
    Path(request): Path<String>,
) -> ApiResult<Json<AnsweredRequest>> {
    let request = RequestId::from(request);
    let found = anywhere(&state.core, &request).await?;
    found
        .map(Json)
        .ok_or_else(|| ApiError::not_found("unknown_request", format!("nobody answered {request}")))
}

/// The refusal of an answer that came too late says who was faster, when a journal knows.
pub async fn or_answered(core: &Arc<Core>, request: &RequestId, refusal: ApiError) -> ApiError {
    if !matches!(refusal.code, "unknown_request" | "not_running") {
        return refusal;
    }
    match anywhere(core, request).await {
        Ok(Some(answered)) => {
            let answered = serde_json::to_value(answered).unwrap_or_default();
            ApiError::conflict(
                "already_answered",
                format!("request {request} is already answered"),
            )
            .with("answered", answered)
        }
        _ => refusal,
    }
}

async fn anywhere(core: &Arc<Core>, request: &RequestId) -> ApiResult<Option<AnsweredRequest>> {
    let (core, request) = (Arc::clone(core), request.clone());
    tokio::task::spawn_blocking(move || {
        let journals = journals(&core);
        journals.into_iter().find_map(|(run, path)| {
            let answered = in_journal(&path, &request)?;
            Some(AnsweredRequest {
                execution: run,
                ..answered
            })
        })
    })
    .await
    .map_err(ApiError::internal)
}

/// The run of each journal; `None`: a chat.
fn journals(core: &Core) -> Vec<(Option<ExecutionId>, PathBuf)> {
    let mut found: Vec<(SystemTime, (Option<ExecutionId>, PathBuf))> = Vec::new();
    let mut add = |run: Option<ExecutionId>, path: PathBuf| {
        if let Ok(written) = std::fs::metadata(&path).and_then(|m| m.modified()) {
            found.push((written, (run, path)));
        }
    };
    for (run, path) in core.run_journals() {
        add(Some(run), path);
    }
    for project in core.project_ids() {
        let Ok(state) = core.project_state(&project) else {
            continue;
        };
        for chat in state.chats.keys() {
            add(None, core.layout.chat_events(&project, chat));
        }
    }
    found.sort_by_key(|(written, _)| std::cmp::Reverse(*written));
    found.into_iter().map(|(_, journal)| journal).collect()
}

fn in_journal(path: &FsPath, request: &RequestId) -> Option<AnsweredRequest> {
    // Reading the text is much cheaper than its events, and most journals do not know the request.
    let text = std::fs::read_to_string(path).ok()?;
    if request.as_str().is_empty() || !text.contains(request.as_str()) {
        return None;
    }
    let events = honeypot_store::read_from::<ExecutionEvent>(path, 1).ok()?;
    events.iter().rev().find_map(|event| answer(event, request))
}

fn answer(event: &EventEnvelope<ExecutionEvent>, wanted: &RequestId) -> Option<AnsweredRequest> {
    let by = |device: &Option<DeviceRef>| match device {
        Some(_) => AnsweredBy::Phone,
        None => AnsweredBy::Pc,
    };
    let (outcome, by, device) = match &event.event {
        ExecutionEvent::PermissionAnswered {
            request,
            decision,
            device,
        } if request == wanted => {
            let outcome = match decision {
                PermissionDecision::Deny => AnsweredOutcome::Denied,
                PermissionDecision::AllowOnce
                | PermissionDecision::AllowAlwaysProject
                | PermissionDecision::AllowAlwaysAgent => AnsweredOutcome::Allowed,
            };
            (outcome, by(device), device)
        }
        ExecutionEvent::HumanAnswered {
            request,
            answer,
            by: actor,
            device,
            ..
        } if request == wanted => {
            let outcome = match answer {
                HumanAnswer::Approve { .. } => AnsweredOutcome::Approved,
                HumanAnswer::Reject { .. } => AnsweredOutcome::ChangesRequested,
                HumanAnswer::Reply { .. }
                | HumanAnswer::Retry
                | HumanAnswer::Skip
                | HumanAnswer::Abort => AnsweredOutcome::Answered,
            };
            let by = match actor {
                Actor::Concierge => AnsweredBy::Concierge,
                Actor::Human | Actor::Agent(_) => by(device),
            };
            (outcome, by, device)
        }
        _ => return None,
    };
    Some(AnsweredRequest {
        execution: None,
        outcome,
        by,
        device: device.clone(),
        at: event.ts,
    })
}
