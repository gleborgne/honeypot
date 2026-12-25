//! The model of each role of a team (spec §4 "A model per role").

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::{get, put};
use axum::{Json, Router};
use honeypot_core::HarnessKind;
use honeypot_core::roles::{RoleFallback, RoleModel, TeamRole, recommended};
use serde::Serialize;

use super::{ApiJson, settings};
use crate::AppState;
use crate::core::Core;
use crate::error::{ApiError, ApiResult};
use crate::roles::{chosen, refused};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/roles", get(list))
        .route("/roles/{role}", put(choose))
}

#[derive(Debug, Serialize)]
pub struct RolesView {
    roles: Vec<RoleView>,
    /// What the agents of the root folder and of its projects run on.
    models: Vec<RoleModel>,
}

#[derive(Debug, Serialize)]
struct RoleView {
    role: TeamRole,
    /// `null`: like the agent, its file decides.
    choice: Option<RoleModel>,
    /// The choice cannot work now: the role runs as if there were none.
    fallback: Option<RoleFallback>,
    /// `null`: HoneyPot recommends nothing for the accounts it can use.
    recommended: Option<RoleModel>,
}

/// What the agents run on, each once.
pub(super) fn models(core: &Core) -> Vec<RoleModel> {
    let catalog = core.catalog();
    let mut found: Vec<RoleModel> = Vec::new();
    let mut add = |agents: std::collections::BTreeMap<
        &str,
        &honeypot_config::ConfigFile<honeypot_config::model::AgentDef>,
    >| {
        for file in agents.into_values() {
            let model = RoleModel {
                harness: file.value.harness,
                model: file.value.model.clone(),
                effort: file.value.effort.as_ref().map(ToString::to_string),
            };
            if !found.contains(&model) {
                found.push(model);
            }
        }
    };
    add(catalog.agents_for(None));
    for project in catalog.projects.keys() {
        add(catalog.agents_for(Some(project)));
    }
    found
}

fn view(core: &Core) -> RolesView {
    let chosen = chosen(core);
    let claude = core.unusable(HarnessKind::Claude).is_none();
    let recommended = |role| {
        let model = recommended(role, HarnessKind::Claude).filter(|_| claude)?;
        Some(RoleModel {
            harness: HarnessKind::Claude,
            model: Some(model.to_owned()),
            effort: None,
        })
    };
    let roles = TeamRole::ALL.map(|role| {
        let choice = chosen.get(role).cloned();
        RoleView {
            role,
            fallback: choice.as_ref().and_then(|c| refused(core, role, c)),
            choice,
            recommended: recommended(role),
        }
    });
    RolesView {
        roles: roles.into(),
        models: models(core),
    }
}

/// `GET /roles`.
async fn list(State(state): State<AppState>) -> ApiResult<Json<RolesView>> {
    seen(&state).await
}

/// `PUT /roles/{role}`: a model, or `null` for "like the agent".
async fn choose(
    State(state): State<AppState>,
    Path(role): Path<TeamRole>,
    ApiJson(model): ApiJson<Option<RoleModel>>,
) -> ApiResult<Json<RolesView>> {
    settings::change_role(&state.core, role, model)?;
    seen(&state).await
}

/// Off the async threads: it reads the settings and the accounts.
async fn seen(state: &AppState) -> ApiResult<Json<RolesView>> {
    let core = Arc::clone(&state.core);
    let view = tokio::task::spawn_blocking(move || view(&core)).await;
    view.map(Json).map_err(ApiError::internal)
}
