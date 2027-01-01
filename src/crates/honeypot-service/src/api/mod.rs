//! REST API v1 (JSON) and the WebSocket. Documented in `API.md`.

mod accounts;
mod afterword;
mod agent_review;
mod agent_tasks;
mod answered;
mod approve_close;
mod beside;
mod catalog;
mod chat_tasks;
mod chats;
mod code;
mod concierge;
mod config;
mod control;
mod conversation;
mod deletion;
mod deliver;
mod documents;
mod effects;
mod executions;
mod folders;
mod groups;
mod harness_models;
mod inbox;
mod launch_preview;
mod logbook;
mod mobile;
mod orphans;
mod place_files;
mod places;
pub(crate) use places::{PlaceReads, task_places as places_of_task};
mod planning;
mod points;
mod preflight;
mod private_drafts;
mod private_notes;
mod project_conversation;
mod project_memory;
mod project_overview;
mod projects;
mod pulls;
pub(crate) use pulls::write_about_pull;
mod result;
mod review;
mod roles;
mod runs;
mod sessions;
pub(crate) use sessions::TranscriptCache;
mod receipts;
mod repeats;
pub(crate) use receipts::Turns;
pub(crate) use repeats::{launch_repeat, resolve_launch};
mod request_step;
mod settings;
mod sign_in;
mod step_agents;
mod task_activity;
mod task_attachments;
mod task_glance;
mod task_search;
mod tasks;
mod team;
mod thread;
mod tickets;
mod update_hold;
mod verdict;
mod visit;
mod ws;

pub(crate) use agent_review::{settle_all as settle_reviews, start_asked as start_asked_reviews};
pub(crate) use agent_tasks::install as install_task_host;
pub(crate) use chats::{ChatDigest, resume_signed_out as resume_signed_out_chats};
pub(crate) use control::{reopen_gates, resume_interrupted};
pub(crate) use documents::{
    install as install_document_host, is_same_text, part as document_part, publish_as,
    settle_answers, text as document_text, texts as document_texts, versions as document_versions,
};
pub(crate) use inbox::watch_stall_alerts;
pub(crate) use planning::run_due_launches;
pub(crate) use points::settle_all as settle_points;
pub(crate) use runs::{install as install_run_host, on_execution_event, steps_brief, summary_path};
pub(crate) use settings::apply_machine_settings;
pub(crate) use task_glance::glance;
pub(crate) use tasks::{is_active, task_progress, unknown_task};
pub(crate) use team::settle_teams;
pub(crate) use thread::{hand_over, recipient, thread_of};

use axum::extract::{DefaultBodyLimit, FromRequest, FromRequestParts, State};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use honeypot_core::{ExecutionId, ProjectId, TaskId};
use serde_json::json;

use crate::AppState;
use crate::error::ApiError;

/// JSON body whose parse errors become [`ApiError`]s.
#[derive(FromRequest)]
#[from_request(via(axum::Json), rejection(ApiError))]
pub struct ApiJson<T>(pub T);

/// Query string whose parse errors become [`ApiError`]s.
#[derive(FromRequestParts)]
#[from_request(via(axum::extract::Query), rejection(ApiError))]
pub struct ApiQuery<T>(pub T);

pub use deletion::finish_deletions;
pub use review::Issued;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/info", get(info))
        .route("/status", get(status))
        // Projects
        .route("/projects", get(projects::list).post(projects::add))
        .route("/projects/{project}", delete(projects::remove))
        .merge(group_routes())
        .merge(config_routes())
        // Catalog
        .route("/catalog/agents", get(catalog::agents))
        .route("/catalog/orchestrations", get(catalog::orchestrations))
        .route("/catalog/diagnostics", get(catalog::diagnostics))
        .route("/catalog/reload", post(catalog::reload))
        // Tasks and kanban. The `/projects/{project}/tasks` routes are the same tasks, seen
        // from one project.
        .route("/tasks", get(tasks::list_all).post(tasks::create_any))
        .route(
            "/tasks/{task}",
            get(tasks::get_any)
                .patch(tasks::update_any)
                .delete(deletion::remove_task),
        )
        .route("/tasks/{task}/deletion", get(deletion::preview))
        .route("/tasks/{task}/disk-usage", get(deletion::disk_usage))
        .route("/tasks/{task}/projects", put(tasks::link_projects))
        // The conversation of the task, over all its runs
        .route("/tasks/{task}/thread", get(thread::get))
        .route(
            "/tasks/{task}/request-steps/{execution}/{agent}/{seq}",
            get(request_step::get),
        )
        .route("/tasks/{task}/agents", get(thread::agents))
        .route(
            "/tasks/{task}/messages",
            post(thread::write).layer(DefaultBodyLimit::max(sessions::MESSAGE_BODY_LIMIT)),
        )
        // Documents of the agents and of the human, notes of the agents
        .route("/tasks/{task}/documents", get(documents::list))
        .route(
            "/tasks/{task}/documents/{name}",
            get(documents::get)
                .put(documents::put)
                .layer(DefaultBodyLimit::max(documents::BODY_LIMIT)),
        )
        .route(
            "/tasks/{task}/documents/{name}/items/{item}",
            post(documents::set_item),
        )
        .route(
            "/tasks/{task}/documents/{name}/items/{item}/comments",
            post(documents::comment),
        )
        .route("/tasks/{task}/notes", get(documents::notes))
        .merge(place_routes())
        .merge(visit::routes())
        .merge(logbook::routes())
        .merge(documents::reading_routes())
        .merge(private_notes::routes())
        .merge(project_memory::routes())
        .merge(pulls::routes())
        .merge(repeats::routes())
        .merge(project_conversation::routes())
        .merge(project_overview::routes())
        .merge(private_drafts::routes())
        .merge(points::routes())
        .merge(team::routes())
        .merge(result::routes())
        .merge(orphans::routes())
        .route(
            "/projects/{project}/tasks",
            get(tasks::list).post(tasks::create),
        )
        .route(
            "/projects/{project}/tasks/{task}",
            get(tasks::get)
                .patch(tasks::update)
                .delete(deletion::remove_project_task),
        )
        .nest("/tasks/{task}", task_actions())
        .nest("/projects/{project}/tasks/{task}", task_actions())
        .route("/projects/{project}/kanban", get(tasks::project_kanban))
        .route("/kanban", get(tasks::global_kanban))
        // Executions
        .route("/launch-preview", post(launch_preview::preview))
        .route("/folders", get(folders::list))
        // The code an agent of another machine starts from
        .route("/code", post(code::of_launch))
        .route("/code/here", post(code::here))
        .route("/code/push", post(code::push))
        .route("/origins", get(code::origins))
        .route(
            "/projects/{project}/launch-effects",
            get(effects::of_launches),
        )
        .route("/executions/{execution}", get(executions::get))
        .route("/executions/{execution}/cancel", post(executions::cancel))
        .route("/executions/{execution}/events", get(executions::events))
        .route(
            "/executions/{execution}/artifacts",
            get(executions::artifacts),
        )
        .route(
            "/executions/{execution}/artifacts/{*name}",
            get(executions::artifact),
        )
        .route("/executions/{execution}/diff", get(review::diff))
        .route("/executions/{execution}/review", get(review::get))
        .route(
            "/executions/{execution}/review/guide",
            get(review::guide::get),
        )
        .route(
            "/executions/{execution}/requests/{request}/answer",
            post(inbox::answer_in_execution)
                .layer(DefaultBodyLimit::max(sessions::MESSAGE_BODY_LIMIT)),
        )
        .route(
            "/executions/{execution}/requests/{request}/effects",
            get(effects::get),
        )
        // Agent sessions as a chat, human messages (§6 "Mode chat")
        .route("/executions/{execution}/sessions", get(sessions::list))
        .route(
            "/executions/{execution}/sessions/{agent}/transcript",
            get(sessions::get_transcript),
        )
        .route(
            "/executions/{execution}/sessions/{agent}/messages",
            post(sessions::send).layer(DefaultBodyLimit::max(sessions::MESSAGE_BODY_LIMIT)),
        )
        .route(
            "/executions/{execution}/attachments/{file}",
            get(sessions::attachment),
        )
        // Free chats (§9)
        .route("/chat-count/waiting", get(chats::waiting))
        .route(
            "/projects/{project}/chats",
            get(chats::list).post(chats::create),
        )
        .route("/chats/{chat}", get(chats::get).delete(chats::delete))
        .route(
            "/chats/{chat}/messages",
            post(chats::send).layer(DefaultBodyLimit::max(sessions::MESSAGE_BODY_LIMIT)),
        )
        .route(
            "/chats/{chat}/requests/{request}/answer",
            post(chats::answer),
        )
        .route("/chats/{chat}/stop", post(chats::stop))
        .route("/chats/{chat}/attachments/{file}", get(chats::attachment))
        // Inbox
        .route("/inbox", get(inbox::list))
        .route("/alerts/{id}/dismiss", post(inbox::dismiss_alert))
        .route(
            "/inbox/{request}/answer",
            post(inbox::answer).layer(DefaultBodyLimit::max(sessions::MESSAGE_BODY_LIMIT)),
        )
        .route("/requests/{request}/answer", get(answered::get))
        .route("/proposals/{proposal}/accept", post(inbox::accept_proposal))
        .route(
            "/proposals/{proposal}/dismiss",
            post(inbox::dismiss_proposal),
        )
        // WebSocket
        .route("/events", get(ws::events))
        .merge(control_and_planning_routes())
        .merge(conversation::routes())
        .merge(sign_in::routes())
        .merge(mobile::routes())
        .merge(accounts::routes())
        .merge(settings_routes())
}

/// The places where a task works, their files, and the actions on them.
/// The groups the projects are arranged in.
fn group_routes() -> Router<AppState> {
    Router::new()
        .route("/groups", get(groups::tree).post(groups::create))
        .route("/groups/restore", post(groups::restore))
        .route(
            "/groups/{group}",
            axum::routing::patch(groups::rename).delete(groups::remove),
        )
        .route("/groups/{group}/place", put(groups::move_group))
        .route("/projects/{project}/place", put(groups::place_project))
}

fn place_routes() -> Router<AppState> {
    Router::new()
        .route("/tasks/{task}/places", get(places::list))
        .route("/tasks/{task}/files", get(place_files::find))
        .route(
            "/tasks/{task}/places/{place}/folder",
            get(place_files::folder),
        )
        .route(
            "/tasks/{task}/places/{place}/file",
            get(place_files::file)
                .put(place_files::save)
                .layer(DefaultBodyLimit::max(place_files::SAVE_BODY_LIMIT)),
        )
        .route("/tasks/{task}/places/{place}/diff", get(place_files::diff))
        .route("/tasks/{task}/places/{place}/commit", post(places::commit))
        .route("/tasks/{task}/places/{place}/push", post(places::push))
        .route("/tasks/{task}/places/{place}/merge", post(deliver::merge))
        .route(
            "/tasks/{task}/places/{place}/pull-request",
            post(deliver::pull_request),
        )
}

/// What can be done on a task, the same under `/tasks/{task}` and under
/// `/projects/{project}/tasks/{task}` (`tasks::TaskPath`).
fn task_actions() -> Router<AppState> {
    Router::new()
        .route(
            "/dependencies/{dependency}",
            put(tasks::add_dependency).delete(tasks::remove_dependency),
        )
        .route(
            "/attachments",
            get(task_attachments::list)
                .post(task_attachments::upload)
                .layer(DefaultBodyLimit::max(task_attachments::BODY_LIMIT)),
        )
        .route(
            "/attachments/{file}",
            get(task_attachments::get).delete(task_attachments::remove),
        )
        .route("/close", post(tasks::close))
        .route("/approve-and-close", post(approve_close::approve_and_close))
        .route("/reopen", post(tasks::reopen))
        .route("/snooze", post(tasks::snooze))
        .route("/unsnooze", post(tasks::unsnooze))
        .route("/pin", post(tasks::pin))
        .route("/unpin", post(tasks::unpin))
        .merge(agent_review::task_routes())
        .route(
            "/executions",
            get(executions::list_for_task).post(executions::start),
        )
        .route("/launch-effects", get(effects::of_task_launches))
        .route(
            "/schedule",
            put(planning::schedule).delete(planning::unschedule),
        )
}

/// Machine settings and a clean stop (first launch, global settings).
fn settings_routes() -> Router<AppState> {
    Router::new()
        .route("/settings", get(settings::get).put(settings::put))
        .route("/settings/resume-on-reset", put(settings::resume_on_reset))
        .route("/shutdown", post(settings::shutdown))
        .route(
            "/update-hold",
            get(update_hold::get)
                .post(update_hold::hold)
                .delete(update_hold::release),
        )
        .merge(roles::routes())
        .merge(tickets::routes())
        .merge(agent_review::project_routes())
        // The concierge (spec §17)
        .route("/concierge", get(concierge::get))
        .route("/concierge/digest", post(concierge::digest))
        .route(
            "/concierge/agent",
            post(concierge::create_agent).put(concierge::put_agent),
        )
}

/// Editing the root folder (`config.rs`): projects, prompts, agents, orchestrations.
fn config_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/projects/{project}/config",
            get(config::get_project).put(config::put_project),
        )
        .route("/projects/{project}/prompt", put(config::put_prompt))
        .route(
            "/projects/{project}/repos/status",
            get(config::repos_status),
        )
        .route(
            "/projects/{project}/learned-permissions",
            get(config::learned_permissions),
        )
        .route(
            "/projects/{project}/learned-permissions/{category}",
            delete(config::revoke_learned),
        )
        .route("/catalog/agents", post(config::create_agent))
        .route(
            "/catalog/agents/{name}",
            get(config::get_agent)
                .put(config::put_agent)
                .delete(config::delete_agent),
        )
        .route("/catalog/agents/{name}/used-by", get(config::agent_used_by))
        .route(
            "/catalog/orchestrations",
            post(config::create_orchestration),
        )
        .route(
            "/catalog/orchestrations/{name}",
            get(config::get_orchestration)
                .put(config::put_orchestration)
                .delete(config::delete_orchestration),
        )
        .route(
            "/catalog/orchestrations/{name}/used-by",
            get(config::orchestration_used_by),
        )
        .route(
            "/catalog/validate-orchestration",
            post(config::validate_orchestration),
        )
}

/// Execution control (pause, cancel a step, go back), cockpit extras and planning of
/// the `To do` column.
fn control_and_planning_routes() -> Router<AppState> {
    Router::new()
        .route("/executions/{execution}/pause", post(control::pause))
        .route("/executions/{execution}/resume", post(control::resume))
        .route(
            "/executions/{execution}/steps/cancel",
            post(control::cancel_step),
        )
        .route("/executions/{execution}/rewind", post(control::rewind))
        .route("/executions/{execution}/agents", get(control::agents))
        .route("/harnesses", get(control::harnesses))
        .route("/harnesses/{quota}/retry", post(control::retry_quota))
        .route("/harnesses/{quota}/models", get(harness_models::list))
        .route(
            "/projects/{project}/todo-order",
            get(planning::todo_order).put(planning::set_todo_order),
        )
        .route("/todo-order", put(planning::set_global_order))
}

async fn info(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "api": honeypot_core::API_VERSION,
        "machine": {
            "id": state.machine.id,
            "name": state.machine.name,
            "os": std::env::consts::OS,
        },
        "data_dir": state.core.layout.root(),
        "root": state.core.root,
    }))
}

async fn status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let core = &state.core;
    let catalog = core.catalog();
    let errors = catalog
        .diagnostics
        .iter()
        .filter(|d| d.severity == honeypot_config::Severity::Error)
        .count();
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "root": core.root,
        "data_dir": core.layout.root(),
        "projects": core.project_ids(),
        "live_executions": core.engine.live_executions(),
        "diagnostics": { "errors": errors, "warnings": catalog.diagnostics.len() - errors },
        "startup": core.startup,
        // Host problems, as codes the clients translate (`platform::warnings`).
        "warnings": crate::platform::warnings(),
    }))
}

pub(crate) fn project_id(raw: String) -> ProjectId {
    ProjectId::from(raw)
}

pub(crate) fn task_id(raw: String) -> TaskId {
    TaskId::from(raw)
}

pub(crate) fn execution_id(raw: String) -> ExecutionId {
    ExecutionId::from(raw)
}
