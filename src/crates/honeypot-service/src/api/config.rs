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
//!   empty `AGENTS.md`, then adds the project. Without `id`, a free one is made from
//!   `config.name` (`apis`, `apis-2`…): names may repeat, ids do not.
//!   201 `{id, created: true, path, hash}`; 409 `config_exists` when the given `id` is used.
//!   (`{id}` alone adds an existing project, as before.)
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

use honeypot_config::load_root;
use honeypot_config::model::PermissionPolicy;
use honeypot_config::validate::validate;
use honeypot_config::writer::{RootWriter, WriteError};
use honeypot_core::{ExecutionId, LearnScope};

use crate::AppState;
use crate::core::{Core, Frame, lock};
use crate::error::{ApiError, ApiResult};

mod agents;
mod named_files;
mod orchestrations;
mod projects;
mod responses;

use agents::file_stem;
pub use agents::{agent_used_by, create_agent, delete_agent, get_agent, put_agent};
pub use named_files::ItemQuery;
use named_files::{delete_item, item_json};
pub use orchestrations::{
    create_orchestration, delete_orchestration, get_orchestration, orchestration_used_by,
    put_orchestration, validate_orchestration,
};
pub(crate) use projects::{create_project, delete_project_files};
pub use projects::{
    get_project, learned_permissions, put_project, put_prompt, repos_status, revoke_learned,
};
pub use responses::LangQuery;
use responses::{
    agent_file, check_project, diagnostics_json, location_of, not_found, orchestration_file,
    unknown_project, usage_json,
};
pub(super) use responses::{bad_request, locale, saved_json, write_error};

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
    pub(in crate::api) fn write_root<T>(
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
