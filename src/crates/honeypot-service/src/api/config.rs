//! Editing the root folder from the app: projects, `AGENTS.md`, agents, orchestrations,
//! learned permissions. The YAML files stay the source of truth: every write goes through
//! [`honeypot_config::writer`] (atomic, validated, hash-checked), then the catalog is reloaded
//! and a `config_changed` frame is sent on the WebSocket (after `catalog_reloaded`).
//!
//! # Contract (all under `/api/v1`, Bearer token)
//!
//! Files are read with a `hash` (SHA-256 of the content). A write sends the hash it started
//! from; a file changed in between is refused with **409 `config_conflict`** and
//! `error.current_hash` (`null` when the file is gone). Content that does not validate is
//! refused with **422 `invalid_config`** and `error.diagnostics`. Nothing is written then.
//!
//! A diagnostic: `{severity: "error"|"warning", key, args: {..}, message, path, line?, column?}`
//! (`message` in the `?lang=` language, `en` by default; `line`/`column` 1-based when known).
//! A successful write returns `Saved`: `{path, hash, warnings: [diagnostic]}`.
//! `project` in a query or body is where a file **lives** (absent = root level); for a read it is
//! the project the name is **seen from** (a project definition hides the root one).
//!
//! Projects:
//! - `POST /projects` `{id?, config: ProjectConfig}`: creates `projects/<id>/project.yaml` and an
//!   empty `AGENTS.md`, then adds the project. `id` defaults to a slug of `config.name`.
//!   201 `{id, created: true, path, hash}`; 409 `config_exists`. (`{id}` alone adds an existing
//!   project, as before.)
//! - `GET /projects/{p}/config`: `{id, path, hash, text, config, prompt: {path, hash|null, text}}`.
//! - `PUT /projects/{p}/config` `{hash, config}`: `Saved`. Top-level keys that did not change
//!   keep their text and comments; comments inside a changed key are lost.
//!   `{hash, text}` instead writes the YAML text as typed (all comments kept); a YAML error is
//!   an `invalid_config` diagnostic with its line and column. 400 `bad_request` without exactly
//!   one of `config` and `text`.
//! - `PUT /projects/{p}/prompt` `{hash|null, text}`: writes `AGENTS.md` (`null` = must not exist
//!   yet). `Saved`.
//! - `DELETE /projects/{p}?files=true`: removes the project from HoneyPot and, with `files`,
//!   deletes `projects/<p>/` (409 `repo_inside_project` when a repository lies inside it). The
//!   repositories themselves are never touched.
//! - `GET /projects/{p}/repos/status`: `[{name, path, exists, git, branch, dirty, ahead, behind}]`
//!   (read-only; `ahead`/`behind` are `null` without an upstream).
//! - `GET /projects/{p}/learned-permissions`: `{project: {path, hash, rules},
//!   agents: [{name, project, path, rules}]}`, `rules` being a permission policy.
//! - `DELETE /projects/{p}/learned-permissions/{category}?agent=&pattern=`: revokes a learned
//!   rule of the project (or of the agent seen from it): the whole category (`edit_files`,
//!   `run_commands`, `network`, `delete_files`, `git_push`) or one `pattern`. `Saved`;
//!   404 `unknown_rule`.
//!
//! Agents (`GET /catalog/agents?project=` lists them):
//! - `GET /catalog/agents/{name}?project=`: `{name, scope: "root"|"project", project, path,
//!   hash, text, definition, used_by}`.
//! - `GET /catalog/agents/{name}/used-by?project=`: `[{kind: "orchestration"|"agent"|"project",
//!   name, project, path}]`.
//! - `POST /catalog/agents` `{project?, name?, definition? | template? | from?, from_project?}`:
//!   one of a structured definition (its `name`), a template (`blank`, `developer`, `reviewer`)
//!   with `name`, or a copy of the agent `from` (seen from `from_project`, default `project`)
//!   with `name`. 201 `Saved`; 409 `config_exists`; 422 `invalid_name`, `unknown_template`.
//! - `PUT /catalog/agents/{name}?project=` `{hash, definition}`: `Saved`. The name cannot change.
//! - `DELETE /catalog/agents/{name}?project=&hash=&force=`: 409 `config_in_use` with
//!   `error.used_by` unless `force=true`; 200 `{path, used_by}`.
//!
//! Orchestrations (`GET /catalog/orchestrations?project=` lists them):
//! - `GET /catalog/orchestrations/{name}?project=`: as agents, `text` being the raw YAML.
//! - `GET /catalog/orchestrations/{name}/used-by?project=`: other orchestrations' `use:`.
//! - `POST /catalog/orchestrations` `{project?, text? | template?, name?, agent? | from?,
//!   from_project?}`: raw YAML, a template (`single-agent`, `plan-then-build`) whose agent steps
//!   use `agent` (default: the first agent visible), or a copy. 201 `Saved`.
//! - `PUT /catalog/orchestrations/{name}?project=` `{hash, text}`: the raw YAML, comments kept.
//! - `POST /catalog/validate-orchestration` `{project?, name?, text}`: always 200
//!   `{valid, diagnostics}`, nothing written (`name`: the orchestration being edited).
//! - `DELETE /catalog/orchestrations/{name}?project=&hash=&force=`: as agents.
//!
//! Other errors: 404 `unknown_project`, `config_not_found`; 404 `unknown_rule`; 400
//! `bad_request`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use honeypot_config::model::{AgentDef, PermissionPolicy, ProjectConfig};
use honeypot_config::usage::{self, Usage, UserKind};
use honeypot_config::validate::validate;
use honeypot_config::writer::{
    self, Located, NewAgent, NewOrchestration, RootWriter, Saved, WriteError, read_text,
};
use honeypot_config::{Catalog, ConfigFile, Severity, load_root};
use honeypot_core::{ExecutionId, LearnScope, ProjectId};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiJson, ApiQuery};
use crate::AppState;
use crate::core::{Core, Frame, lock};
use crate::error::{ApiError, ApiResult};

/// One writer at a time (API calls, learned permissions).
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// What a write touched, for the `config_changed` frame.
pub(super) struct Touched {
    kind: &'static str,
    name: String,
    project: Option<String>,
    path: PathBuf,
    exists: bool,
}

impl Core {
    /// Runs a write against a freshly loaded catalog (the file watcher may lag), under the
    /// write lock; on success reloads the catalog and announces the change.
    pub(super) fn write_root<T>(
        &self,
        f: impl FnOnce(&RootWriter) -> Result<(T, Touched), WriteError>,
    ) -> Result<T, WriteError> {
        let _guard = lock(&WRITE_LOCK);
        let mut catalog = load_root(&self.root);
        validate(&mut catalog);
        let (out, touched) = f(&RootWriter::new(&self.root, &catalog))?;
        self.reload_catalog();
        self.publish(Frame::ConfigChanged {
            kind: touched.kind,
            name: touched.name,
            project: touched.project,
            path: touched.path,
            exists: touched.exists,
        });
        Ok(out)
    }

    /// Writes an "always allow" answer into the root folder (spec §5): the project's
    /// `project.yaml`, or the file of the agent as seen from the project.
    pub(crate) fn persist_learned(
        &self,
        execution: &ExecutionId,
        agent: &str,
        tool: &str,
        rule: &PermissionPolicy,
        scope: LearnScope,
    ) {
        if rule.is_empty() {
            tracing::info!(%execution, agent, tool, "learned permission fits no category: kept for this execution only");
            return;
        }
        let Some(exec) = self.exec_ref(execution) else {
            tracing::warn!(%execution, "learned permission of an unknown execution: not written");
            return;
        };
        let project = exec.project.as_str().to_owned();
        let result = self.write_root(|w| match scope {
            LearnScope::Project => {
                let saved = w.learn_for_project(&project, rule)?;
                let touched = touched("project", &project, Some(&project), &saved.path);
                Ok((saved, touched))
            }
            LearnScope::Agent => {
                let (location, path) = agent_file(w.catalog, Some(&project), agent)
                    .ok_or_else(|| WriteError::NotFound(PathBuf::from(agent)))?;
                let saved = w.learn_for_agent(location.as_deref(), &path, rule)?;
                let touched = touched("agent", agent, location.as_deref(), &saved.path);
                Ok((saved, touched))
            }
        });
        match result {
            Ok(saved) => {
                tracing::info!(path = %saved.path.display(), agent, tool, "learned permission written")
            }
            Err(e) => tracing::warn!(error = %e, agent, tool, "learned permission not written"),
        }
    }
}

pub(super) fn touched(
    kind: &'static str,
    name: &str,
    project: Option<&str>,
    path: &Path,
) -> Touched {
    Touched {
        kind,
        name: name.to_owned(),
        project: project.map(str::to_owned),
        path: path.to_path_buf(),
        exists: true,
    }
}

/// Runs blocking file work off the async runtime.
pub(super) async fn blocking<T: Send + 'static>(
    state: &AppState,
    f: impl FnOnce(&Core) -> ApiResult<T> + Send + 'static,
) -> ApiResult<T> {
    let core = Arc::clone(&state.core);
    tokio::task::spawn_blocking(move || f(&core))
        .await
        .map_err(ApiError::internal)?
}

// ---------------------------------------------------------------------------
// JSON shapes and errors
// ---------------------------------------------------------------------------

pub(super) fn locale(lang: Option<&str>) -> String {
    lang.and_then(honeypot_i18n::normalize_locale)
        .unwrap_or_else(|| honeypot_i18n::DEFAULT_LOCALE.to_owned())
}

fn diagnostic_json(d: &Located, locale: &str) -> Value {
    let args: serde_json::Map<String, Value> = d
        .diagnostic
        .args
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Value::String(v.clone())))
        .collect();
    json!({
        "severity": match d.diagnostic.severity { Severity::Error => "error", Severity::Warning => "warning" },
        "key": d.diagnostic.key,
        "args": args,
        "message": d.diagnostic.message_in(locale),
        "path": d.diagnostic.path,
        "line": d.line,
        "column": d.column,
    })
}

fn diagnostics_json(items: &[Located], locale: &str) -> Value {
    Value::Array(items.iter().map(|d| diagnostic_json(d, locale)).collect())
}

pub(super) fn saved_json(saved: &Saved, locale: &str) -> Value {
    json!({
        "path": saved.path,
        "hash": saved.hash,
        "warnings": diagnostics_json(&saved.warnings, locale),
    })
}

fn usage_json(users: &[Usage]) -> Value {
    Value::Array(
        users
            .iter()
            .map(|u| {
                json!({
                    "kind": match u.kind {
                        UserKind::Orchestration => "orchestration",
                        UserKind::Agent => "agent",
                        UserKind::Project => "project",
                    },
                    "name": u.name,
                    "project": u.project,
                    "path": u.path,
                })
            })
            .collect(),
    )
}

pub(super) fn write_error(e: WriteError, locale: &str) -> ApiError {
    let message = e.to_string();
    match e {
        WriteError::Conflict { current, .. } => {
            ApiError::conflict("config_conflict", message).with("current_hash", current)
        }
        WriteError::Invalid { diagnostics, .. } => ApiError::invalid("invalid_config", message)
            .with("diagnostics", diagnostics_json(&diagnostics, locale)),
        WriteError::Exists(_) => ApiError::conflict("config_exists", message),
        WriteError::NotFound(_) => ApiError::not_found("config_not_found", message),
        WriteError::InvalidName(_) => ApiError::invalid("invalid_name", message),
        WriteError::UnknownTemplate(_) => ApiError::invalid("unknown_template", message),
        WriteError::UnknownRule(_) => ApiError::not_found("unknown_rule", message),
        WriteError::RepoInsideHome(_) => ApiError::conflict("repo_inside_project", message),
        WriteError::Io { .. } => ApiError::internal(message),
    }
}

fn unknown_project(p: &str) -> ApiError {
    ApiError::not_found(
        "unknown_project",
        format!("no project {p} in the root folder"),
    )
}

fn check_project(catalog: &Catalog, project: Option<&str>) -> ApiResult<()> {
    match project {
        Some(p) if !catalog.projects.contains_key(p) => Err(unknown_project(p)),
        _ => Ok(()),
    }
}

pub(super) fn bad_request(message: &str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "bad_request", message)
}

/// The project a file lives in (`None` = root level).
fn location_of(catalog: &Catalog, path: &Path) -> Option<String> {
    catalog
        .projects
        .iter()
        .find(|(_, e)| path.starts_with(&e.home_dir))
        .map(|(k, _)| k.clone())
}

/// Location and path of the agent `name` seen from `project`.
fn agent_file(
    catalog: &Catalog,
    project: Option<&str>,
    name: &str,
) -> Option<(Option<String>, PathBuf)> {
    let path = catalog.agents_for(project).get(name)?.path.clone();
    Some((location_of(catalog, &path), path))
}

/// Location and path of the orchestration `name` seen from `project`.
fn orchestration_file(
    catalog: &Catalog,
    project: Option<&str>,
    name: &str,
) -> Option<(Option<String>, PathBuf)> {
    let path = catalog.orchestrations_for(project).get(name)?.path.clone();
    Some((location_of(catalog, &path), path))
}

fn not_found(kind: &str, name: &str) -> ApiError {
    ApiError::not_found("config_not_found", format!("no {kind} {name}"))
}

// ---------------------------------------------------------------------------
// Projects
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct LangQuery {
    pub(super) lang: Option<String>,
}

/// Creates a project (`POST /projects` with a `config`), then adds it.
pub(crate) async fn create_project(
    state: &AppState,
    id: Option<String>,
    config: ProjectConfig,
    lang: Option<String>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let locale = locale(lang.as_deref());
    blocking(state, move |core| {
        let id = id.unwrap_or_else(|| writer::slugify(&config.name));
        let saved = core
            .write_root(|w| {
                let saved = w.create_project(&id, &config)?;
                let t = touched("project", &id, Some(&id), &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        core.add_project(&ProjectId::from(id.as_str()))?;
        Ok((
            StatusCode::CREATED,
            Json(json!({ "id": id, "created": true, "path": saved.path, "hash": saved.hash })),
        ))
    })
    .await
}

pub async fn get_project(
    State(state): State<AppState>,
    UrlPath(project): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let entry = catalog
            .projects
            .get(&project)
            .ok_or_else(|| unknown_project(&project))?;
        let path = entry.config.path.clone();
        let file = read_text(&path)
            .map_err(ApiError::internal)?
            .ok_or_else(|| not_found("project", &project))?;
        let prompt_path = RootWriter::new(&core.root, &catalog).prompt_file(&project);
        let prompt = read_text(&prompt_path).map_err(ApiError::internal)?;
        Ok(Json(json!({
            "id": project,
            "path": path,
            "hash": file.hash,
            "text": file.text,
            "config": entry.config.value,
            "prompt": {
                "path": prompt_path,
                "hash": prompt.as_ref().map(|p| p.hash.clone()),
                "text": prompt.map(|p| p.text).unwrap_or_default(),
            },
        })))
    })
    .await
}

#[derive(Deserialize)]
pub struct PutProject {
    hash: String,
    /// The structured content (targeted patch of the file)...
    #[serde(default)]
    config: Option<ProjectConfig>,
    /// ...or the YAML text as typed (comments kept). Exactly one of the two.
    #[serde(default)]
    text: Option<String>,
}

pub async fn put_project(
    State(state): State<AppState>,
    UrlPath(project): UrlPath<String>,
    ApiQuery(q): ApiQuery<LangQuery>,
    ApiJson(body): ApiJson<PutProject>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        check_project(&core.catalog(), Some(&project))?;
        if body.config.is_some() == body.text.is_some() {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "send exactly one of `config` and `text`",
            ));
        }
        let saved = core
            .write_root(|w| {
                let saved = match (&body.config, &body.text) {
                    (Some(config), _) => w.update_project(&project, &body.hash, config)?,
                    (None, text) => w.update_project_text(
                        &project,
                        &body.hash,
                        text.as_deref().unwrap_or_default(),
                    )?,
                };
                let t = touched("project", &project, Some(&project), &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok(Json(saved_json(&saved, &locale)))
    })
    .await
}

#[derive(Deserialize)]
pub struct PutPrompt {
    /// Hash of the `AGENTS.md` read, `null` when it did not exist.
    hash: Option<String>,
    text: String,
}

pub async fn put_prompt(
    State(state): State<AppState>,
    UrlPath(project): UrlPath<String>,
    ApiJson(body): ApiJson<PutPrompt>,
) -> ApiResult<Json<Value>> {
    let locale = locale(None);
    blocking(&state, move |core| {
        check_project(&core.catalog(), Some(&project))?;
        let saved = core
            .write_root(|w| {
                let saved = w.write_prompt(&project, body.hash.as_deref(), &body.text)?;
                let t = touched("prompt", &project, Some(&project), &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok(Json(saved_json(&saved, &locale)))
    })
    .await
}

/// Deletes `projects/<p>/` (`DELETE /projects/{p}?files=true`, after removing it).
pub(crate) fn delete_project_files(core: &Core, project: &str) -> ApiResult<()> {
    core.write_root(|w| {
        let dir = w.delete_project_files(project)?;
        let mut t = touched("project", project, Some(project), &dir);
        t.exists = false;
        Ok(((), t))
    })
    .map_err(|e| write_error(e, &locale(None)))
}

pub async fn repos_status(
    State(state): State<AppState>,
    UrlPath(project): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let entry = catalog
            .projects
            .get(&project)
            .ok_or_else(|| unknown_project(&project))?;
        let repos: Vec<Value> = entry
            .config
            .value
            .repos
            .iter()
            .map(|repo| {
                let path = Path::new(&repo.path);
                let path = if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    entry.home_dir.join(path)
                };
                let exists = path.is_dir();
                let status = exists
                    .then(|| honeypot_git::Repo::open(&path).ok())
                    .flatten()
                    .and_then(|r| r.status_summary().ok());
                json!({
                    "name": repo.name,
                    "path": path,
                    "exists": exists,
                    "git": status.is_some(),
                    "branch": status.as_ref().and_then(|s| s.branch.clone()),
                    "dirty": status.as_ref().map(|s| s.dirty),
                    "ahead": status.as_ref().and_then(|s| s.ahead),
                    "behind": status.as_ref().and_then(|s| s.behind),
                })
            })
            .collect();
        Ok(Json(Value::Array(repos)))
    })
    .await
}

pub async fn learned_permissions(
    State(state): State<AppState>,
    UrlPath(project): UrlPath<String>,
) -> ApiResult<Json<Value>> {
    let catalog = state.core.catalog();
    let entry = catalog
        .projects
        .get(&project)
        .ok_or_else(|| unknown_project(&project))?;
    let agents: Vec<Value> = catalog
        .agents_for(Some(&project))
        .into_iter()
        .filter(|(_, f)| !f.value.learned_permissions.is_empty())
        .map(|(name, f)| {
            json!({
                "name": name,
                "project": location_of(&catalog, &f.path),
                "path": f.path,
                "rules": f.value.learned_permissions,
            })
        })
        .collect();
    Ok(Json(json!({
        "project": {
            "path": entry.config.path,
            "rules": entry.config.value.learned_permissions,
        },
        "agents": agents,
    })))
}

#[derive(Deserialize)]
pub struct RevokeQuery {
    /// Agent (seen from the project) whose rule to revoke; absent = the project's rule.
    agent: Option<String>,
    /// One pattern of a pattern list; absent = the whole category.
    pattern: Option<String>,
    lang: Option<String>,
}

pub async fn revoke_learned(
    State(state): State<AppState>,
    UrlPath((project, category)): UrlPath<(String, String)>,
    ApiQuery(q): ApiQuery<RevokeQuery>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        check_project(&core.catalog(), Some(&project))?;
        let pattern = q.pattern.as_deref();
        let saved = core
            .write_root(|w| match q.agent.as_deref() {
                None => {
                    let saved = w.revoke_for_project(&project, &category, pattern)?;
                    let t = touched("project", &project, Some(&project), &saved.path);
                    Ok((saved, t))
                }
                Some(agent) => {
                    let (location, path) = agent_file(w.catalog, Some(&project), agent)
                        .ok_or_else(|| WriteError::NotFound(PathBuf::from(agent)))?;
                    let saved =
                        w.revoke_for_agent(location.as_deref(), &path, &category, pattern)?;
                    let t = touched("agent", agent, location.as_deref(), &saved.path);
                    Ok((saved, t))
                }
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok(Json(saved_json(&saved, &locale)))
    })
    .await
}

// ---------------------------------------------------------------------------
// Agents and orchestrations
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct ItemQuery {
    project: Option<String>,
    lang: Option<String>,
    /// Delete: hash of the file read (optional).
    hash: Option<String>,
    /// Delete even when something uses it.
    #[serde(default)]
    force: bool,
}

/// `GET` of one agent or orchestration file.
fn item_json<T: serde::Serialize>(
    catalog: &Catalog,
    view: Option<&str>,
    name: &str,
    file: &ConfigFile<T>,
    used_by: &[Usage],
) -> ApiResult<Value> {
    let text = read_text(&file.path)
        .map_err(ApiError::internal)?
        .ok_or_else(|| not_found("file", name))?;
    let location = location_of(catalog, &file.path);
    let scope = if view.is_some() && location.as_deref() == view {
        "project"
    } else {
        "root"
    };
    Ok(json!({
        "name": name,
        "scope": scope,
        "project": location,
        "path": file.path,
        "hash": text.hash,
        "text": text.text,
        "definition": serde_json::to_value(&file.value).unwrap_or(Value::Null),
        "used_by": usage_json(used_by),
    }))
}

pub async fn get_agent(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let view = q.project.as_deref();
        check_project(&catalog, view)?;
        let agents = catalog.agents_for(view);
        let file = agents
            .get(name.as_str())
            .ok_or_else(|| not_found("agent", &name))?;
        let used_by = usage::agent_users(&catalog, &file.path);
        item_json(&catalog, view, &name, file, &used_by).map(Json)
    })
    .await
}

pub async fn agent_used_by(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    let catalog = state.core.catalog();
    check_project(&catalog, q.project.as_deref())?;
    let (_, path) = agent_file(&catalog, q.project.as_deref(), &name)
        .ok_or_else(|| not_found("agent", &name))?;
    Ok(Json(usage_json(&usage::agent_users(&catalog, &path))))
}

#[derive(Deserialize)]
pub struct CreateAgent {
    project: Option<String>,
    name: Option<String>,
    definition: Option<AgentDef>,
    template: Option<String>,
    from: Option<String>,
    from_project: Option<String>,
}

pub async fn create_agent(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LangQuery>,
    ApiJson(body): ApiJson<CreateAgent>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let project = body.project.as_deref();
        check_project(&catalog, project)?;
        let new = match (body.definition, body.template, body.from) {
            (Some(def), None, None) => NewAgent::Definition(Box::new(def)),
            (None, Some(template), None) => NewAgent::Template {
                template,
                name: body.name.ok_or_else(|| bad_request("name is required"))?,
            },
            (None, None, Some(from)) => {
                let seen_from = body.from_project.as_deref().or(project);
                let (_, path) = agent_file(&catalog, seen_from, &from)
                    .ok_or_else(|| not_found("agent", &from))?;
                NewAgent::Duplicate {
                    from: path,
                    name: body.name.ok_or_else(|| bad_request("name is required"))?,
                }
            }
            _ => {
                return Err(bad_request(
                    "give exactly one of definition, template or from",
                ));
            }
        };
        let saved = core
            .write_root(|w| {
                let saved = w.create_agent(project, new)?;
                let name = file_stem(&saved.path);
                let t = touched("agent", &name, project, &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok((StatusCode::CREATED, Json(saved_json(&saved, &locale))))
    })
    .await
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[derive(Deserialize)]
pub struct PutAgent {
    hash: String,
    definition: AgentDef,
}

pub async fn put_agent(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
    ApiJson(body): ApiJson<PutAgent>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        let catalog = core.catalog();
        check_project(&catalog, q.project.as_deref())?;
        let (location, path) = agent_file(&catalog, q.project.as_deref(), &name)
            .ok_or_else(|| not_found("agent", &name))?;
        let saved = core
            .write_root(|w| {
                let saved =
                    w.update_agent(location.as_deref(), &path, &body.hash, &body.definition)?;
                let t = touched("agent", &name, location.as_deref(), &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok(Json(saved_json(&saved, &locale)))
    })
    .await
}

/// Deletes an agent or orchestration file, refusing while something uses it (unless forced).
fn delete_item(
    core: &Core,
    kind: &'static str,
    name: &str,
    q: &ItemQuery,
) -> ApiResult<Json<Value>> {
    let catalog = core.catalog();
    check_project(&catalog, q.project.as_deref())?;
    let found = match kind {
        "agent" => agent_file(&catalog, q.project.as_deref(), name),
        _ => orchestration_file(&catalog, q.project.as_deref(), name),
    };
    let (location, path) = found.ok_or_else(|| not_found(kind, name))?;
    let used_by = match kind {
        "agent" => usage::agent_users(&catalog, &path),
        _ => usage::orchestration_users(&catalog, &path),
    };
    if !used_by.is_empty() && !q.force {
        return Err(ApiError::conflict(
            "config_in_use",
            format!("{kind} {name} is used by {} file(s)", used_by.len()),
        )
        .with("used_by", usage_json(&used_by)));
    }
    let locale = locale(q.lang.as_deref());
    core.write_root(|_| {
        writer::remove_file(&path, q.hash.as_deref())?;
        let mut t = touched(kind, name, location.as_deref(), &path);
        t.exists = false;
        Ok(((), t))
    })
    .map_err(|e| write_error(e, &locale))?;
    Ok(Json(
        json!({ "path": path, "used_by": usage_json(&used_by) }),
    ))
}

pub async fn delete_agent(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| delete_item(core, "agent", &name, &q)).await
}

pub async fn get_orchestration(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let view = q.project.as_deref();
        check_project(&catalog, view)?;
        let orchestrations = catalog.orchestrations_for(view);
        let file = orchestrations
            .get(name.as_str())
            .ok_or_else(|| not_found("orchestration", &name))?;
        let used_by = usage::orchestration_users(&catalog, &file.path);
        let mut item = item_json(&catalog, view, &name, file, &used_by)?;
        item["tasks"] = orchestration_tasks(core, &catalog, &file.path);
        Ok(Json(item))
    })
    .await
}

/// The open tasks that run the orchestration at `path`: their latest execution uses it, or a
/// launch is planned with it. Only in the projects where that file is the one seen by name.
fn orchestration_tasks(core: &Core, catalog: &Catalog, path: &Path) -> Value {
    let mut out = Vec::new();
    for project in catalog.projects.keys() {
        let orchestrations = catalog.orchestrations_for(Some(project.as_str()));
        let Some((&name, _)) = orchestrations.iter().find(|(_, f)| f.path == path) else {
            continue;
        };
        let id = ProjectId::from(project.as_str());
        let Ok(state) = core.project_board(&id) else {
            continue;
        };
        for (task, record) in state.of_project(&id) {
            if record.is_closed() {
                continue;
            }
            let runs = record
                .executions
                .last()
                .is_some_and(|e| e.orchestration == name);
            let planned = state
                .scheduled
                .get(task)
                .is_some_and(|s| s.orchestration == name);
            if runs || planned {
                out.push(json!({ "project": project, "id": task, "title": record.title }));
            }
        }
    }
    Value::Array(out)
}

pub async fn orchestration_used_by(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    let catalog = state.core.catalog();
    check_project(&catalog, q.project.as_deref())?;
    let (_, path) = orchestration_file(&catalog, q.project.as_deref(), &name)
        .ok_or_else(|| not_found("orchestration", &name))?;
    Ok(Json(usage_json(&usage::orchestration_users(
        &catalog, &path,
    ))))
}

#[derive(Deserialize)]
pub struct CreateOrchestration {
    project: Option<String>,
    name: Option<String>,
    text: Option<String>,
    template: Option<String>,
    agent: Option<String>,
    from: Option<String>,
    from_project: Option<String>,
}

pub async fn create_orchestration(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LangQuery>,
    ApiJson(body): ApiJson<CreateOrchestration>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let project = body.project.as_deref();
        check_project(&catalog, project)?;
        let new = match (body.text, body.template, body.from) {
            (Some(text), None, None) => NewOrchestration::Text(text),
            (None, Some(template), None) => NewOrchestration::Template {
                template,
                name: body.name.ok_or_else(|| bad_request("name is required"))?,
                agent: body.agent,
            },
            (None, None, Some(from)) => {
                let seen_from = body.from_project.as_deref().or(project);
                let (_, path) = orchestration_file(&catalog, seen_from, &from)
                    .ok_or_else(|| not_found("orchestration", &from))?;
                NewOrchestration::Duplicate {
                    from: path,
                    name: body.name.ok_or_else(|| bad_request("name is required"))?,
                }
            }
            _ => return Err(bad_request("give exactly one of text, template or from")),
        };
        let saved = core
            .write_root(|w| {
                let saved = w.create_orchestration(project, new)?;
                let name = file_stem(&saved.path);
                let t = touched("orchestration", &name, project, &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok((StatusCode::CREATED, Json(saved_json(&saved, &locale))))
    })
    .await
}

#[derive(Deserialize)]
pub struct PutOrchestration {
    hash: String,
    text: String,
}

pub async fn put_orchestration(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
    ApiJson(body): ApiJson<PutOrchestration>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        let catalog = core.catalog();
        check_project(&catalog, q.project.as_deref())?;
        let (location, path) = orchestration_file(&catalog, q.project.as_deref(), &name)
            .ok_or_else(|| not_found("orchestration", &name))?;
        let saved = core
            .write_root(|w| {
                let saved =
                    w.update_orchestration(location.as_deref(), &path, &body.hash, &body.text)?;
                let t = touched("orchestration", &name, location.as_deref(), &saved.path);
                Ok((saved, t))
            })
            .map_err(|e| write_error(e, &locale))?;
        Ok(Json(saved_json(&saved, &locale)))
    })
    .await
}

#[derive(Deserialize)]
pub struct ValidateBody {
    project: Option<String>,
    /// The orchestration being edited, `None` for a new one.
    name: Option<String>,
    text: String,
}

pub async fn validate_orchestration(
    State(state): State<AppState>,
    ApiQuery(q): ApiQuery<LangQuery>,
    ApiJson(body): ApiJson<ValidateBody>,
) -> ApiResult<Json<Value>> {
    let locale = locale(q.lang.as_deref());
    blocking(&state, move |core| {
        let catalog = core.catalog();
        let view = body.project.as_deref();
        check_project(&catalog, view)?;
        let existing = body
            .name
            .as_deref()
            .and_then(|n| orchestration_file(&catalog, view, n));
        let (location, path) = match existing {
            Some((location, path)) => (location, Some(path)),
            None => (body.project.clone(), None),
        };
        let writer = RootWriter::new(&core.root, &catalog);
        let diagnostics =
            writer.check_orchestration_text(location.as_deref(), path.as_deref(), &body.text);
        Ok(Json(json!({
            "valid": !diagnostics.iter().any(Located::is_error),
            "diagnostics": diagnostics_json(&diagnostics, &locale),
        })))
    })
    .await
}

pub async fn delete_orchestration(
    State(state): State<AppState>,
    UrlPath(name): UrlPath<String>,
    ApiQuery(q): ApiQuery<ItemQuery>,
) -> ApiResult<Json<Value>> {
    blocking(&state, move |core| {
        delete_item(core, "orchestration", &name, &q)
    })
    .await
}
