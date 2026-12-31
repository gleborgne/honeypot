//! Machine settings (`GET/PUT /settings`), harness health and a clean stop (`POST /shutdown`).
//!
//! The settings live in the data folder (`honeypot_store::MachineSettings`). Limits, the
//! long-wait delay, the stall alert thresholds and the concierge settings apply at once; a new root folder needs a restart of the service, which the
//! view says (`restart_required`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use honeypot_core::ProjectId;
use honeypot_core::mobile::MobileChange;
use honeypot_core::roles::{RoleModel, TeamRole};
use honeypot_engine::scheduler::QuotaKey;
use honeypot_harness::doctor::{self, HarnessHealth};
use honeypot_store::{MachineSettings, SettingsError, parse_quota_key};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::ApiJson;
use crate::error::{ApiError, ApiResult};
use crate::{AppState, Core, RootSource};

/// How long a harness health check is reused.
const HEALTH_TTL: Duration = Duration::from_secs(30);

/// One writer at a time on `settings.json`.
static WRITE: Mutex<()> = Mutex::new(());

/// What `GET /settings` returns.
#[derive(Debug, Serialize)]
pub struct SettingsView {
    pub settings: MachineSettings,
    /// The root folder the service loaded.
    pub active_root: PathBuf,
    pub root_source: RootSource,
    pub data_dir: PathBuf,
    /// The saved root folder differs from the loaded one: restart the service to use it.
    pub restart_required: bool,
}

fn view(state: &AppState, settings: MachineSettings) -> SettingsView {
    let active_root = state.core.root.clone();
    let restart_required = state.root_source == RootSource::Settings
        && settings.root.as_ref().is_some_and(|r| *r != active_root);
    SettingsView {
        settings,
        active_root,
        root_source: state.root_source,
        data_dir: state.core.layout.root().to_path_buf(),
        restart_required,
    }
}

fn settings_error(e: SettingsError) -> ApiError {
    match e {
        SettingsError::Read { .. } | SettingsError::Parse { .. } | SettingsError::Write { .. } => {
            ApiError::internal(e)
        }
        _ => ApiError::invalid(e.code(), e.to_string()),
    }
}

/// Applies the limits and the long-wait delay of the settings to the scheduler, keeping the
/// per-project limits the engine sets itself.
pub fn apply_limits(core: &Core, settings: &MachineSettings) {
    let scheduler = core.engine.scheduler();
    let mut limits = scheduler.inspect(|s| s.limits().clone());
    limits.total = settings.harness_limits.total.map(|n| n as usize);
    limits.per_quota = settings
        .harness_limits
        .per_harness
        .iter()
        .filter_map(|(key, limit)| {
            let (harness, account) = parse_quota_key(key)?;
            Some((QuotaKey { harness, account }, *limit as usize))
        })
        .collect();
    limits.long_wait_after = settings.long_wait();
    scheduler.set_limits(limits);
}

/// At startup: the limits of `settings.json`. A broken file is logged, not fatal.
pub fn apply_machine_settings(core: &Core) {
    match MachineSettings::load(&core.layout) {
        Ok(settings) => {
            apply_limits(core, &settings);
            core.set_stall_settings(settings.stall_alerts);
            core.accounts.set_warn_from(settings.limits_warn_from);
            core.accounts.set_resume_on_reset(settings.resume_on_reset);
            core.concierge
                .set_settings(settings.concierge.clone(), settings.language.clone());
        }
        Err(e) => tracing::warn!(error = %e, "machine settings ignored"),
    }
}

pub async fn get(State(state): State<AppState>) -> ApiResult<Json<SettingsView>> {
    let settings = MachineSettings::load(&state.core.layout).map_err(settings_error)?;
    Ok(Json(view(&state, settings)))
}

/// Turns the ways in of the phones on or off: only `PUT /mobile` does.
pub fn change_mobile(core: &Core, change: MobileChange) -> ApiResult<()> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut settings = MachineSettings::load(&core.layout).map_err(settings_error)?;
    let mobile = &mut settings.mobile;
    mobile.tailscale = change.tailscale.unwrap_or(mobile.tailscale);
    mobile.lan = change.lan.unwrap_or(mobile.lan);
    settings.save(&core.layout).map_err(settings_error)
}

/// What a role runs on, `None` for "like the agent": only `PUT /roles/{role}` does.
pub fn change_role(core: &Core, role: TeamRole, model: Option<RoleModel>) -> ApiResult<()> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut settings = MachineSettings::load(&core.layout).map_err(settings_error)?;
    settings.roles.set(role, model);
    settings.validate().map_err(settings_error)?;
    settings.save(&core.layout).map_err(settings_error)
}

/// The accounts the tickets are read with: only the routes of `/tickets/accounts` change them.
pub fn change_ticket_accounts<T>(
    core: &Core,
    change: impl FnOnce(&mut MachineSettings) -> ApiResult<T>,
) -> ApiResult<T> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut settings = MachineSettings::load(&core.layout).map_err(settings_error)?;
    let done = change(&mut settings)?;
    settings.save(&core.layout).map_err(settings_error)?;
    Ok(done)
}

/// Whether the launches of `project` ask for a review: the last answer of the human.
pub fn remember_review(core: &Core, project: &ProjectId, on: bool) -> ApiResult<()> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut settings = MachineSettings::load(&core.layout).map_err(settings_error)?;
    let changed = match on {
        true => settings.agent_review.insert(project.clone()),
        false => settings.agent_review.remove(project),
    };
    if !changed {
        return Ok(());
    }
    settings.save(&core.layout).map_err(settings_error)
}

#[derive(Deserialize)]
pub struct ResumeOnReset {
    on: bool,
}

/// Whether work stopped by an empty quota starts again by itself.
pub async fn resume_on_reset(
    State(state): State<AppState>,
    ApiJson(body): ApiJson<ResumeOnReset>,
) -> ApiResult<StatusCode> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut settings = MachineSettings::load(&state.core.layout).map_err(settings_error)?;
    settings.resume_on_reset = body.on;
    settings.save(&state.core.layout).map_err(settings_error)?;
    state.core.accounts.set_resume_on_reset(body.on);
    Ok(StatusCode::NO_CONTENT)
}

/// Replaces the settings, but `mobile`: an app that shows older ones must not open a door the
/// human closed. The roles, the reviews at launch and the ticket accounts stay too: they have their own routes, and
/// an older app does not know them. The root folder must be an existing folder.
pub async fn put(
    State(state): State<AppState>,
    ApiJson(mut settings): ApiJson<MachineSettings>,
) -> ApiResult<Json<SettingsView>> {
    settings.validate().map_err(settings_error)?;
    if let Some(root) = &settings.root
        && !root.is_dir()
    {
        return Err(ApiError::invalid(
            "root_not_found",
            format!("{} is not a folder", root.display()),
        ));
    }
    {
        let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
        // A file that cannot be read may still hold the doors of the phones: it is not replaced.
        let kept = MachineSettings::load(&state.core.layout).map_err(settings_error)?;
        settings.mobile = kept.mobile;
        settings.roles = kept.roles;
        settings.agent_review = kept.agent_review;
        settings.resume_on_reset = kept.resume_on_reset;
        settings.ticket_accounts = kept.ticket_accounts;
        settings.hidden_ticket_accounts = kept.hidden_ticket_accounts;
        settings.save(&state.core.layout).map_err(settings_error)?;
    }
    apply_limits(&state.core, &settings);
    state.core.set_stall_settings(settings.stall_alerts);
    state.core.accounts.set_warn_from(settings.limits_warn_from);
    state
        .core
        .concierge
        .set_settings(settings.concierge.clone(), settings.language.clone());
    Ok(Json(view(&state, settings)))
}

/// Stops the service cleanly (the desktop app restarts it on another root folder).
pub async fn shutdown(State(state): State<AppState>) -> Json<serde_json::Value> {
    tracing::info!("shutdown asked through the API");
    let core = Arc::clone(&state.core);
    // Answer first, then stop: the graceful shutdown waits for open requests.
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        core.signal_shutdown();
    });
    Json(json!({ "stopping": true }))
}

/// Health of the harnesses (installed, version, logged in), cached [`HEALTH_TTL`].
pub async fn harness_health() -> Vec<HarnessHealth> {
    static CACHE: Mutex<Option<(Instant, Vec<HarnessHealth>)>> = Mutex::new(None);
    if let Some((at, health)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
        && at.elapsed() < HEALTH_TTL
    {
        return health.clone();
    }
    let health = doctor::check_all().await;
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), health.clone()));
    health
}
