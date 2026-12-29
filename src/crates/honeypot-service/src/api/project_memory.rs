//! The memory of a project (spec §11): the facts the user keeps, those the agents propose and
//! the files every agent of the project may read.
//!
//! An agent only proposes: a fact is remembered when the user says so.

use std::sync::Mutex;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use honeypot_core::ProjectId;
use honeypot_core::project_memory::{
    Fact, MAX_FACT_CHARS, MAX_WAITING_FACTS, ProjectMemory, SharedFile, is_same_fact, memory_index,
    search_facts,
};
use honeypot_engine::tools::{ToolError, ToolErrorCode};
use honeypot_engine::{MemoryCaller, notes};
use honeypot_store::{MemoryStore, NewProposal};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use super::task_attachments::{self, clean_name};
use super::{ApiJson, ApiQuery, project_id};
use crate::AppState;
use crate::core::{Core, Frame, lock};
use crate::error::{ApiError, ApiResult};

/// One writer at a time: a click and an agent never lose each other's change.
static WRITING: Mutex<()> = Mutex::new(());

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/projects/{project}/memory", get(read))
        .route("/projects/{project}/memory/facts", post(add))
        .route(
            "/projects/{project}/memory/facts/{fact}",
            put(edit).delete(remove),
        )
        .route(
            "/projects/{project}/memory/proposals/{proposal}/keep",
            post(keep),
        )
        .route(
            "/projects/{project}/memory/proposals/{proposal}/refuse",
            post(refuse),
        )
        .route(
            "/projects/{project}/memory/proposals/{proposal}/restore",
            post(restore),
        )
        .route(
            "/projects/{project}/memory/files",
            post(add_file).layer(DefaultBodyLimit::max(task_attachments::BODY_LIMIT)),
        )
        .route(
            "/projects/{project}/memory/files/{file}",
            delete(remove_file),
        )
}

pub(super) fn store_of(core: &Core, project: &ProjectId) -> ApiResult<MemoryStore> {
    core.project(project)?;
    let catalog = core.catalog();
    let entry = catalog.projects.get(project.as_str()).ok_or_else(|| {
        ApiError::not_found(
            "unknown_project",
            format!("no project {project} in the root folder"),
        )
    })?;
    Ok(MemoryStore::new(&core.layout, project, &entry.home_dir))
}

/// A fact as it is kept: trimmed, not empty, not too long.
fn checked(text: &str) -> ApiResult<String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::invalid("empty_fact", "the fact is empty"));
    }
    if text.chars().count() > MAX_FACT_CHARS {
        return Err(ApiError::invalid(
            "fact_too_long",
            format!("a fact has {MAX_FACT_CHARS} characters at most: one idea"),
        ));
    }
    Ok(text.to_owned())
}

fn unknown_fact(id: &str) -> ApiError {
    ApiError::not_found("unknown_fact", format!("no fact {id}"))
}

fn changed(core: &Core, project: &ProjectId) {
    core.publish(Frame::ProjectSheetChanged {
        project: project.clone(),
    });
}

#[derive(Deserialize)]
struct FactBody {
    text: String,
}

#[derive(Default, Deserialize)]
struct KeepBody {
    /// Other words than those of the agent.
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize)]
struct FileName {
    name: String,
}

async fn read(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<ProjectMemory>> {
    let store = store_of(&state.core, &project_id(project))?;
    Ok(Json(store.read().map_err(ApiError::internal)?))
}

async fn add(
    State(state): State<AppState>,
    Path(project): Path<String>,
    ApiJson(body): ApiJson<FactBody>,
) -> ApiResult<(StatusCode, Json<Fact>)> {
    let project = project_id(project);
    let store = store_of(&state.core, &project)?;
    let text = checked(&body.text)?;
    let fact = {
        let _guard = lock(&WRITING);
        let added = store.add_fact(&text, None, Timestamp::now());
        added.map_err(ApiError::internal)?
    };
    changed(&state.core, &project);
    Ok((StatusCode::CREATED, Json(fact)))
}

async fn edit(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
    ApiJson(body): ApiJson<FactBody>,
) -> ApiResult<Json<Fact>> {
    let project = project_id(project);
    let store = store_of(&state.core, &project)?;
    let text = checked(&body.text)?;
    let fact = {
        let _guard = lock(&WRITING);
        let edited = store.edit_fact(&id, &text).map_err(ApiError::internal)?;
        edited.ok_or_else(|| unknown_fact(&id))?
    };
    changed(&state.core, &project);
    Ok(Json(fact))
}

async fn remove(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let project = project_id(project);
    let store = store_of(&state.core, &project)?;
    {
        let _guard = lock(&WRITING);
        if !store.delete_fact(&id).map_err(ApiError::internal)? {
            return Err(unknown_fact(&id));
        }
    }
    changed(&state.core, &project);
    Ok(StatusCode::NO_CONTENT)
}

async fn keep(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
    ApiJson(body): ApiJson<KeepBody>,
) -> ApiResult<Json<Fact>> {
    let project = project_id(project);
    let store = store_of(&state.core, &project)?;
    let text = body.text.as_deref().map(checked).transpose()?;
    let fact = {
        let _guard = lock(&WRITING);
        let kept = store.keep(&id, text.as_deref(), Timestamp::now());
        kept.map_err(ApiError::internal)?
            .ok_or_else(|| unknown_fact(&id))?
    };
    changed(&state.core, &project);
    Ok(Json(fact))
}

async fn refuse(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    set_refused(&state.core, project_id(project), &id, true)
}

/// Takes a refusal back: the proposal waits again.
async fn restore(
    State(state): State<AppState>,
    Path((project, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    set_refused(&state.core, project_id(project), &id, false)
}

fn set_refused(core: &Core, project: ProjectId, id: &str, refused: bool) -> ApiResult<StatusCode> {
    let store = store_of(core, &project)?;
    {
        let _guard = lock(&WRITING);
        if !store.refuse(id, refused).map_err(ApiError::internal)? {
            return Err(unknown_fact(id));
        }
    }
    changed(core, &project);
    Ok(StatusCode::NO_CONTENT)
}

/// `POST …/memory/files?name=` with the bytes: the app may be on another machine.
async fn add_file(
    State(state): State<AppState>,
    Path(project): Path<String>,
    ApiQuery(query): ApiQuery<FileName>,
    body: Bytes,
) -> ApiResult<(StatusCode, Json<SharedFile>)> {
    let project = project_id(project);
    let store = store_of(&state.core, &project)?;
    let name = clean_name(&query.name)?;
    let file = {
        let _guard = lock(&WRITING);
        let files = store.files().map_err(ApiError::internal)?;
        if files.iter().any(|f| f.name.eq_ignore_ascii_case(&name)) {
            return Err(ApiError::conflict(
                "shared_file_exists",
                format!("a file called {name} is already shared"),
            ));
        }
        store.add_file(&name, &body).map_err(ApiError::internal)?
    };
    changed(&state.core, &project);
    Ok((StatusCode::CREATED, Json(file)))
}

async fn remove_file(
    State(state): State<AppState>,
    Path((project, name)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let project = project_id(project);
    let store = store_of(&state.core, &project)?;
    {
        let _guard = lock(&WRITING);
        if !store.delete_file(&name).map_err(ApiError::internal)? {
            return Err(ApiError::not_found(
                "unknown_file",
                format!("no shared file {name}"),
            ));
        }
    }
    changed(&state.core, &project);
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// The agents
// ---------------------------------------------------------------------------

fn internal(e: impl std::fmt::Display) -> ToolError {
    ToolError::new(ToolErrorCode::Internal, e.to_string())
}

fn store_for_tool(core: &Core, project: &ProjectId) -> Result<MemoryStore, ToolError> {
    store_of(core, project).map_err(super::runs::api_to_tool)
}

/// The same fact twice is no error: the agent is told where it stands.
pub(super) fn propose(core: &Core, by: &MemoryCaller, fact: &str) -> Result<Value, ToolError> {
    let text = checked(fact).map_err(|e| ToolError::invalid(e.message))?;
    let store = store_for_tool(core, &by.project)?;
    let task_title = by
        .task
        .as_ref()
        .and_then(|id| Some(core.board().tasks.get(id)?.title.clone()))
        .unwrap_or_default();
    {
        let _guard = lock(&WRITING);
        let facts = store.facts().map_err(internal)?;
        if facts.iter().any(|f| is_same_fact(&f.text, &text)) {
            return Ok(json!({ "state": "already_kept" }));
        }
        let proposals = store.proposals().map_err(internal)?;
        if let Some(same) = proposals.iter().find(|p| is_same_fact(&p.text, &text)) {
            let state = if same.refused {
                "refused_by_the_user"
            } else {
                "waiting"
            };
            return Ok(json!({ "state": state }));
        }
        if proposals.iter().filter(|p| !p.refused).count() >= MAX_WAITING_FACTS {
            return Err(ToolError::refused(format!(
                "{MAX_WAITING_FACTS} facts already wait for the user: propose nothing more"
            )));
        }
        let new = NewProposal {
            text,
            author: by.author.clone(),
            task: by.task.clone(),
            task_title,
        };
        store.propose(new, Timestamp::now()).map_err(internal)?;
    }
    changed(core, &by.project);
    Ok(json!({ "state": "waiting" }))
}

pub(super) fn search(core: &Core, project: &ProjectId, query: &str) -> Result<Value, ToolError> {
    let facts = store_for_tool(core, project)?.facts().map_err(internal)?;
    let found: Vec<&str> = search_facts(&facts, query)
        .iter()
        .map(|f| f.text.as_str())
        .collect();
    Ok(json!({ "facts": found }))
}

/// Empty when it cannot be read: an agent starts all the same.
pub(super) fn index(core: &Core, project: &ProjectId) -> String {
    let memory = store_of(core, project).and_then(|s| s.read().map_err(ApiError::internal));
    let memory = match memory {
        Ok(memory) => memory,
        Err(e) => {
            tracing::warn!(%project, error = %e, "reading the memory of a project");
            return String::new();
        }
    };
    let topics: Vec<String> = notes::topics(&core.layout.project_notes(project))
        .into_iter()
        .map(|t| t.topic)
        .collect();
    let files = core.layout.project_files(project);
    memory_index(&memory, &files.display().to_string(), &topics)
}
