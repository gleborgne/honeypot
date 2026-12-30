//! The concierge (spec §17): its status and last digest, a digest on demand, and its agent
//! file (`agents/concierge.yaml`, created and changed through structured fields).

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use honeypot_config::model::{AgentDef, Effort};
use honeypot_config::writer::{NewAgent, WriteError, read_text};
use honeypot_core::HarnessKind;
use honeypot_core::concierge::{CONCIERGE_AGENT, WakeTrigger};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::config::{LangQuery, bad_request, blocking, locale, saved_json, touched, write_error};
use super::{ApiJson, ApiQuery};
use crate::AppState;
use crate::concierge::{self, WakeRefusal};
use crate::error::{ApiError, ApiResult};

/// `GET /concierge`.
pub async fn get(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LangQuery>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| Ok(Json(concierge::view(core, &locale)))).await
}

/// `POST /concierge/digest`: a digest now, in the background.
pub async fn digest(State(state): State<AppState>) -> ApiResult<(StatusCode, Json<Value>)> {
    match concierge::wake(&state.core, WakeTrigger::Manual) {
        Ok(_) => Ok((StatusCode::ACCEPTED, Json(json!({ "status": "running" })))),
        // Out of quota: the digest cannot run now; the status says so.
        Err(WakeRefusal::Quota) => Ok((
            StatusCode::ACCEPTED,
            Json(json!({ "status": "quota_paused" })),
        )),
        Err(WakeRefusal::Disabled) => Err(ApiError::conflict(
            "concierge_disabled",
            "the concierge is off (disabled in the settings, an invalid agents/concierge.yaml, or no AI ready to run it)",
        )),
        Err(WakeRefusal::Busy) => Err(ApiError::conflict(
            "concierge_busy",
            "the concierge is already awake",
        )),
        Err(WakeRefusal::Budget) => Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "concierge_budget_exhausted",
            "the concierge used all its wake-ups for today",
        )),
    }
}

#[derive(Deserialize)]
pub struct CreateConcierge {
    harness: HarnessKind,
    model: Option<String>,
    effort: Option<Effort>,
}

/// `POST /concierge/agent`: writes `agents/concierge.yaml` from its template.
pub async fn create_agent(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LangQuery>,
    ApiJson(body): ApiJson<CreateConcierge>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let locale = locale(q.lang.as_deref());
    let result = blocking(&state, move |core| {
        if concierge::agent_file(core).exists {
            return Err(exists());
        }
        let model = body.model.filter(|m| !m.trim().is_empty());
        let saved = core
            .write_root(|w| {
                let new = NewAgent::Concierge {
                    harness: body.harness,
                    model,
                    effort: body.effort,
                };
                let saved = w.create_agent(None, new)?;
                let t = touched("agent", CONCIERGE_AGENT, None, &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| match e {
                WriteError::Exists(_) => exists(),
                e => write_error(e, &locale),
            })?;
        Ok((StatusCode::CREATED, Json(saved_json(&saved, &locale))))
    })
    .await;
    state.core.concierge.poke();
    result
}

fn exists() -> ApiError {
    ApiError::conflict("concierge_exists", "agents/concierge.yaml already exists")
}

fn missing() -> ApiError {
    ApiError::not_found("concierge_missing", "there is no agents/concierge.yaml")
}

/// Applies a patch to the definition: a present key changes its field, `null` clears it,
/// an absent key keeps it.
fn apply_patch(def: &mut AgentDef, patch: &Map<String, Value>) -> ApiResult<()> {
    fn field<T: serde::de::DeserializeOwned>(name: &str, value: &Value) -> ApiResult<T> {
        serde_json::from_value(value.clone())
            .map_err(|e| bad_request(&format!("invalid {name}: {e}")))
    }
    if let Some(value) = patch.get("harness") {
        if value.is_null() {
            return Err(bad_request("harness cannot be removed"));
        }
        def.harness = field("harness", value)?;
    }
    if let Some(value) = patch.get("model") {
        def.model = field::<Option<String>>("model", value)?.filter(|m| !m.trim().is_empty());
    }
    if let Some(value) = patch.get("effort") {
        def.effort = field("effort", value)?;
    }
    if let Some(value) = patch.get("fallback") {
        def.fallback = field::<Option<String>>("fallback", value)?.filter(|f| !f.trim().is_empty());
    }
    Ok(())
}

/// `PUT /concierge/agent`: changes the harness, model, effort or fallback of the concierge,
/// keeping the rest of its file (comments included). `hash` (optional) guards against
/// overwriting a change made meanwhile; without it, the file is read and patched under the
/// write lock.
pub async fn put_agent(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LangQuery>,
    ApiJson(body): ApiJson<Value>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    let Value::Object(patch) = body else {
        return Err(bad_request("the body must be a JSON object"));
    };
    let hash = match patch.get("hash") {
        None | Some(Value::Null) => None,
        Some(Value::String(h)) => Some(h.clone()),
        Some(_) => return Err(bad_request("hash must be a string")),
    };
    let result = blocking(&state, move |core| {
        let file = concierge::agent_file(core);
        if !file.exists {
            return Err(missing());
        }
        let path = file.path;
        let mut failure = None;
        let saved = core.write_root(|w| {
            let current = read_text(&path)?.ok_or_else(|| WriteError::NotFound(path.clone()))?;
            let mut def: AgentDef = match serde_yaml_ng::from_str(&current.text) {
                Ok(def) => def,
                Err(e) => {
                    failure = Some(ApiError::invalid(
                        "invalid_config",
                        format!("{} cannot be read: {e}", path.display()),
                    ));
                    return Err(WriteError::NotFound(path.clone()));
                }
            };
            if let Err(e) = apply_patch(&mut def, &patch) {
                failure = Some(e);
                return Err(WriteError::NotFound(path.clone()));
            }
            let expected = hash.as_deref().unwrap_or(&current.hash);
            let saved = w.update_agent(None, &path, expected, &def)?;
            let t = touched("agent", CONCIERGE_AGENT, None, &saved.path);
            Ok((saved, t))
        });
        match (saved, failure) {
            (_, Some(e)) => Err(e),
            (Ok(saved), None) => Ok(Json(saved_json(&saved, &locale))),
            (Err(WriteError::NotFound(_)), None) => Err(missing()),
            (Err(e), None) => Err(write_error(e, &locale)),
        }
    })
    .await;
    state.core.concierge.poke();
    result
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_patch_changes_clears_and_keeps() {
        let mut def: AgentDef = serde_yaml_ng::from_str(
            "name: concierge\nharness: claude\nmodel: haiku\neffort: low\nfallback: other\n",
        )
        .unwrap();
        let patch = json!({ "harness": "codex", "model": null, "fallback": "x" });
        apply_patch(&mut def, patch.as_object().unwrap()).unwrap();
        assert_eq!(def.harness, HarnessKind::Codex);
        assert_eq!(def.model, None);
        assert_eq!(def.effort, Some(Effort::new("low").unwrap()));
        assert_eq!(def.fallback.as_deref(), Some("x"));
        let bad = json!({ "harness": null });
        assert!(apply_patch(&mut def, bad.as_object().unwrap()).is_err());
        // The levels are those of the harness: only what is not one word is refused.
        let own = json!({ "effort": "xhigh" });
        apply_patch(&mut def, own.as_object().unwrap()).unwrap();
        assert_eq!(def.effort, Some(Effort::new("xhigh").unwrap()));
        let bad = json!({ "effort": "Very high" });
        assert!(apply_patch(&mut def, bad.as_object().unwrap()).is_err());
    }
}
