//! HTTP + WebSocket client of the local HoneyPot service (`honeypot-service/API.md`).
//!
//! Same approach as the `honeypot` CLI: `reqwest` on a tokio runtime, `Authorization: Bearer`,
//! the URL from `HONEYPOT_PORT` (default 7420) and the token from the data folder
//! (`HONEYPOT_DATA_DIR` or the user data folder), unless `--url` / `--token` override them.
//!
//! Every method **blocks** until the service answers: call them off the UI thread (the UI goes
//! through [`super::cache::CachedClient`]). The client owns its runtime, which also runs the
//! WebSocket of [`ServiceClient::subscribe`].
//!
//! Gap of the API v1, degraded here: a launch planned "when the quota comes back" is not in the
//! service: only a launch at a given time is.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use honeypot_core::{ChatId, ExecutionId, ProjectId, RequestId, TaskId};
use honeypot_store::DataLayout;
use jiff::Timestamp;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::api::{self, ApiCatalogEntry, ApiExecution, ApiProject, ApiTask};
use super::ws::{self, Backoff};
use super::*;

/// Default port of the local API (`honeypot_service::DEFAULT_PORT`).
pub const DEFAULT_PORT: u16 = 7420;

/// Where the service listens and how to authenticate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceAddress {
    pub base_url: String,
    /// Given on the command line; otherwise read from `token_file`.
    pub token: Option<String>,
    pub token_file: Option<PathBuf>,
}

impl ServiceAddress {
    /// Same discovery as the CLI. `url` and `token` (command line) win over the environment.
    pub fn discover(url: Option<String>, token: Option<String>) -> Self {
        Self::resolve(
            url,
            token,
            std::env::var("HONEYPOT_PORT").ok(),
            std::env::var_os("HONEYPOT_DATA_DIR").map(PathBuf::from),
            DataLayout::default_location(),
        )
    }

    fn resolve(
        url: Option<String>,
        token: Option<String>,
        port_env: Option<String>,
        data_dir_env: Option<PathBuf>,
        default_layout: Option<DataLayout>,
    ) -> Self {
        let base_url = url.unwrap_or_else(|| {
            let port = port_env
                .and_then(|p| p.trim().parse::<u16>().ok())
                .unwrap_or(DEFAULT_PORT);
            format!("http://127.0.0.1:{port}")
        });
        let layout = data_dir_env.map(DataLayout::new).or(default_layout);
        Self {
            base_url: base_url.trim_end_matches('/').to_owned(),
            token: token.filter(|t| !t.trim().is_empty()),
            token_file: layout.map(|l| l.api_token_file()),
        }
    }
}

pub struct HttpClient {
    base_url: String,
    fixed_token: Option<String>,
    token_file: Option<PathBuf>,
    /// Token read from `token_file`, read again after a 401 (the service may have been reset).
    file_token: Mutex<String>,
    http: reqwest::Client,
    runtime: tokio::runtime::Runtime,
    /// Project of each task seen (the task routes are under `/projects/{p}`).
    task_projects: Mutex<HashMap<TaskId, ProjectId>>,
    /// Ended executions do not change: fetched once.
    finished: Mutex<HashMap<ExecutionId, ApiExecution>>,
    /// Log of each execution, read incrementally from its journal.
    logs: Mutex<HashMap<ExecutionId, ExecLog>>,
}

/// What the client keeps of an execution's journal.
#[derive(Default)]
struct ExecLog {
    /// Last journal `seq` read.
    seq: u64,
    entries: Vec<LogEntry>,
    /// Tool calls per agent (the cockpit lanes).
    activity: api::AgentActivity,
}

impl HttpClient {
    pub fn new(address: ServiceAddress) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("honeypot-http")
            .enable_all()
            .build()
            .expect("tokio runtime of the HTTP client");
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(60))
            .build()
            .expect("HTTP client");
        Self {
            base_url: address.base_url,
            fixed_token: address.token,
            token_file: address.token_file,
            file_token: Mutex::new(String::new()),
            http,
            runtime,
            task_projects: Mutex::new(HashMap::new()),
            finished: Mutex::new(HashMap::new()),
            logs: Mutex::new(HashMap::new()),
        }
    }

    fn token(&self) -> String {
        if let Some(token) = &self.fixed_token {
            return token.clone();
        }
        let mut cached = lock(&self.file_token);
        if cached.is_empty() {
            *cached = read_token(self.token_file.as_ref());
        }
        cached.clone()
    }

    /// Reads the token file again; `true` if the token changed.
    fn reload_token(&self) -> bool {
        if self.fixed_token.is_some() {
            return false;
        }
        let fresh = read_token(self.token_file.as_ref());
        let mut cached = lock(&self.file_token);
        let changed = *cached != fresh;
        *cached = fresh;
        changed
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api/v1{path}", self.base_url)
    }

    /// One request; the body of a 2xx answer as text.
    pub(super) fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> ClientResult<String> {
        let result = self.send_once(method.clone(), path, body);
        if result == Err(ClientError::Unauthorized) && self.reload_token() {
            return self.send_once(method, path, body);
        }
        result
    }

    fn send_once(&self, method: Method, path: &str, body: Option<&Value>) -> ClientResult<String> {
        let mut request = self
            .http
            .request(method, self.url(path))
            .bearer_auth(self.token());
        if let Some(body) = body {
            request = request.json(body);
        }
        self.runtime.block_on(async {
            let response = request.send().await.map_err(|e| {
                if e.is_connect() || e.is_timeout() {
                    ClientError::Unavailable(self.base_url.clone())
                } else {
                    ClientError::BadResponse(e.to_string())
                }
            })?;
            let status = response.status();
            let text = response
                .text()
                .await
                .map_err(|e| ClientError::BadResponse(e.to_string()))?;
            if status.is_success() {
                Ok(text)
            } else {
                Err(api::error_from(status.as_u16(), &text))
            }
        })
    }

    /// One request whatever its status: `(status, body)`. Transport errors and a refused token
    /// are still errors (the token is reloaded once, as in `send`).
    pub(super) fn send_raw(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> ClientResult<(u16, String)> {
        let result = self.send_raw_once(method.clone(), path, body);
        if result == Err(ClientError::Unauthorized) && self.reload_token() {
            return self.send_raw_once(method, path, body);
        }
        result
    }

    fn send_raw_once(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> ClientResult<(u16, String)> {
        let mut request = self
            .http
            .request(method, self.url(path))
            .bearer_auth(self.token());
        if let Some(body) = body {
            request = request.json(body);
        }
        self.runtime.block_on(async {
            let response = request.send().await.map_err(|e| {
                if e.is_connect() || e.is_timeout() {
                    ClientError::Unavailable(self.base_url.clone())
                } else {
                    ClientError::BadResponse(e.to_string())
                }
            })?;
            let status = response.status().as_u16();
            let text = response
                .text()
                .await
                .map_err(|e| ClientError::BadResponse(e.to_string()))?;
            if status == 401 {
                return Err(ClientError::Unauthorized);
            }
            Ok((status, text))
        })
    }

    /// One request with a raw body (an image upload) whatever its status: `(status, body)`.
    /// Transport errors and a refused token are still errors (the token is reloaded once).
    pub(super) fn send_bytes(
        &self,
        method: Method,
        path: &str,
        content_type: &str,
        bytes: &[u8],
    ) -> ClientResult<(u16, String)> {
        let once = || {
            let request = self
                .http
                .request(method.clone(), self.url(path))
                .bearer_auth(self.token())
                .header(reqwest::header::CONTENT_TYPE, content_type)
                .body(bytes.to_vec());
            self.runtime.block_on(async {
                let response = request.send().await.map_err(|e| {
                    if e.is_connect() || e.is_timeout() {
                        ClientError::Unavailable(self.base_url.clone())
                    } else {
                        ClientError::BadResponse(e.to_string())
                    }
                })?;
                let status = response.status().as_u16();
                let text = response
                    .text()
                    .await
                    .map_err(|e| ClientError::BadResponse(e.to_string()))?;
                if status == 401 {
                    return Err(ClientError::Unauthorized);
                }
                Ok((status, text))
            })
        };
        let result = once();
        if result == Err(ClientError::Unauthorized) && self.reload_token() {
            return once();
        }
        result
    }

    pub(super) fn get<T: DeserializeOwned>(&self, path: &str) -> ClientResult<T> {
        let text = self.send(Method::GET, path, None)?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }

    fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> ClientResult<T> {
        let text = self.send(Method::POST, path, Some(body))?;
        serde_json::from_str(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }

    // ------------------------------------------------------------ execution control, planning

    /// Reads the journal events not read yet into the log cache.
    fn read_journal(&self, execution: &ExecutionId) -> ClientResult<()> {
        let from = lock(&self.logs).get(execution).map_or(0, |l| l.seq) + 1;
        let fresh: api::ApiEvents = self.get(&format!(
            "/executions/{}/events?from={from}",
            segment(execution.as_str())
        ))?;
        let mut logs = lock(&self.logs);
        let log = logs.entry(execution.clone()).or_default();
        for envelope in &fresh.events {
            if envelope.seq <= log.seq {
                continue;
            }
            log.seq = envelope.seq;
            log.activity.record(&envelope.event);
            log.entries.extend(api::log_entry(envelope));
        }
        Ok(())
    }

    /// Lanes of a live execution: its agents and their tool calls. Empty when it ended or the
    /// service is older than the route.
    fn lanes(&self, exec: &ApiExecution) -> Vec<LaneView> {
        if exec.is_final() {
            return Vec::new();
        }
        let Ok(agents) = self
            .get::<api::ApiAgents>(&format!("/executions/{}/agents", segment(exec.id.as_str())))
        else {
            return Vec::new();
        };
        // The lanes are as fresh as the log.
        let _ = self.read_journal(&exec.id);
        let waiting: Vec<String> = exec
            .pending
            .iter()
            .filter(|p| p.kind == "permission")
            .filter_map(|p| p.agent.clone())
            .collect();
        let logs = lock(&self.logs);
        let activity = logs.get(&exec.id).map(|l| l.activity.clone());
        api::lanes(&agents.agents, &activity.unwrap_or_default(), &waiting)
    }

    /// Plans the launch of a task at a time typed by the user.
    fn schedule(
        &self,
        project: &ProjectId,
        task: &TaskId,
        at: &str,
        options: &LaunchOptions,
    ) -> ClientResult<()> {
        let at = api::parse_local_time(at, Timestamp::now())?;
        let repos = (!options.repos.is_empty()).then(|| options.repos.clone());
        self.send(
            Method::PUT,
            &format!(
                "/projects/{}/tasks/{}/schedule",
                segment(project.as_str()),
                segment(task.as_str())
            ),
            Some(&json!({
                "at": at.to_string(),
                "orchestration": options.orchestration,
                "mode": mode_name(options.mode),
                "repos": repos,
            })),
        )?;
        Ok(())
    }

    /// Pauses the execution that asked `request` (the inbox's "pause the task").
    fn pause_for(&self, request: &RequestId) -> ClientResult<()> {
        let inbox: api::ApiInbox = self.get("/inbox")?;
        let item = inbox
            .items
            .iter()
            .find(|i| &i.pending.request == request)
            .ok_or_else(|| ClientError::NotFound(request.to_string()))?;
        self.control(&item.execution, ControlAction::Pause)
    }

    // ------------------------------------------------------------ helpers

    fn all_tasks(&self) -> ClientResult<Vec<ApiTask>> {
        let tasks = self.get::<api::ApiKanban>("/kanban")?.tasks();
        let mut map = lock(&self.task_projects);
        for task in &tasks {
            map.insert(task.id.clone(), task.project.clone());
        }
        Ok(tasks)
    }

    pub(super) fn project_of(&self, task: &TaskId) -> ClientResult<ProjectId> {
        if let Some(project) = lock(&self.task_projects).get(task) {
            return Ok(project.clone());
        }
        self.all_tasks()?;
        lock(&self.task_projects)
            .get(task)
            .cloned()
            .ok_or_else(|| ClientError::NotFound(task.to_string()))
    }

    pub(super) fn task_detail(&self, task: &TaskId) -> ClientResult<ApiTask> {
        let project = self.project_of(task)?;
        self.get(&format!(
            "/projects/{}/tasks/{}",
            segment(project.as_str()),
            segment(task.as_str())
        ))
    }

    /// The execution changed: read it again next time.
    pub(super) fn forget(&self, id: &ExecutionId) {
        lock(&self.finished).remove(id);
    }

    /// The cockpit view of any execution of a project.
    pub(super) fn view_of(
        &self,
        project: &ProjectId,
        id: &ExecutionId,
    ) -> ClientResult<ExecutionView> {
        let exec = self.api_execution(id)?;
        let defs = self.definitions(project);
        let mut view = api::execution_view(&exec, defs.get(&exec.orchestration), Timestamp::now());
        view.lanes = self.lanes(&exec);
        // The header counts the changed files and lines; no diff yet (no worktree) counts zero.
        if let Ok(diff) = self.diff(id) {
            view.diff_stats = api::diff_stats(&diff);
        }
        Ok(view)
    }

    fn api_execution(&self, id: &ExecutionId) -> ClientResult<ApiExecution> {
        if let Some(exec) = lock(&self.finished).get(id) {
            return Ok(exec.clone());
        }
        let exec: ApiExecution = self.get(&format!("/executions/{}", segment(id.as_str())))?;
        if exec.is_final() {
            lock(&self.finished).insert(id.clone(), exec.clone());
        }
        Ok(exec)
    }

    /// Catalog entries seen from a project (the root ones when the project left the root folder).
    fn catalog(
        &self,
        kind: &str,
        project: Option<&ProjectId>,
    ) -> ClientResult<Vec<ApiCatalogEntry>> {
        if let Some(project) = project {
            let scoped = self.get(&format!(
                "/catalog/{kind}?project={}",
                segment(project.as_str())
            ));
            match scoped {
                Err(ClientError::Api { code, .. }) if code == "unknown_project" => {}
                other => return other,
            }
        }
        self.get(&format!("/catalog/{kind}"))
    }

    fn definitions(&self, project: &ProjectId) -> HashMap<String, Value> {
        self.catalog("orchestrations", Some(project))
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.name, e.definition))
            .collect()
    }

    fn start_in(
        &self,
        project: &ProjectId,
        task: &TaskId,
        options: &LaunchOptions,
    ) -> ClientResult<ExecutionId> {
        let mode = mode_name(options.mode);
        // No repo listed means "all of them" for the service.
        let repos = (!options.repos.is_empty()).then(|| options.repos.clone());
        let exec: ApiExecution = self.post(
            &format!(
                "/projects/{}/tasks/{}/executions",
                segment(project.as_str()),
                segment(task.as_str())
            ),
            &json!({ "orchestration": options.orchestration, "mode": mode, "repos": repos }),
        )?;
        Ok(exec.id)
    }
}

fn mode_name(mode: WorkMode) -> &'static str {
    match mode {
        WorkMode::Worktree => "worktree",
        WorkMode::CurrentBranch => "current_branch",
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read_token(file: Option<&PathBuf>) -> String {
    file.and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| t.trim().to_owned())
        .unwrap_or_default()
}

/// `GET` path of an image of a conversation.
fn attachment_path(source: &AttachmentSource, file: &str) -> String {
    match source {
        AttachmentSource::Execution(id) => {
            format!(
                "/executions/{}/attachments/{}",
                segment(id.as_str()),
                segment(file)
            )
        }
        AttachmentSource::Chat(id) => {
            format!(
                "/chats/{}/attachments/{}",
                segment(id.as_str()),
                segment(file)
            )
        }
        AttachmentSource::Task(project, task) => {
            format!(
                "/projects/{}/tasks/{}/attachments/{}",
                segment(project.as_str()),
                segment(task.as_str()),
                segment(file)
            )
        }
    }
}

/// Percent-encodes one path segment (ids are plain, names may hold anything).
pub(super) fn segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

impl ServiceClient for HttpClient {
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>> {
        let projects: Vec<ApiProject> = self.get("/projects")?;
        let tasks = self.all_tasks()?;
        Ok(projects
            .into_iter()
            // Only added projects have tasks; the others are in the root folder only.
            .filter(|p| p.added)
            .map(|p| ProjectSummary {
                name: p.name.unwrap_or_default(),
                active_tasks: api::active_tasks(&tasks, &p.id),
                repos: p.repos.into_iter().map(|r| r.name).collect(),
                id: p.id,
            })
            .collect())
    }

    fn addable_projects(&self) -> ClientResult<Vec<ProjectId>> {
        let projects: Vec<ApiProject> = self.get("/projects")?;
        Ok(projects
            .into_iter()
            .filter(|p| !p.added)
            .map(|p| p.id)
            .collect())
    }

    fn add_project(&self, project: &ProjectId) -> ClientResult<()> {
        self.send(
            Method::POST,
            "/projects",
            Some(&json!({ "id": project.as_str() })),
        )?;
        Ok(())
    }

    fn remove_project(&self, project: &ProjectId) -> ClientResult<()> {
        self.send(
            Method::DELETE,
            &format!("/projects/{}", segment(project.as_str())),
            None,
        )?;
        Ok(())
    }

    fn counters(&self) -> ClientResult<Counters> {
        let tasks = self.all_tasks()?;
        // An older service has no `/harnesses`: the header shows no harness.
        let harnesses = self.get::<api::ApiHarnesses>("/harnesses").ok();
        Ok(api::counters(&tasks, harnesses.as_ref()))
    }

    fn kanban(&self) -> ClientResult<Vec<TaskCard>> {
        let tasks = self.all_tasks()?;
        let now = Timestamp::now();
        let mut definitions: HashMap<ProjectId, HashMap<String, Value>> = HashMap::new();
        let mut cards = Vec::with_capacity(tasks.len());
        for task in &tasks {
            // A missing execution leaves the card without progress rather than failing the board.
            let exec = task
                .latest_execution
                .as_ref()
                .and_then(|e| self.api_execution(e).ok());
            let defs = definitions
                .entry(task.project.clone())
                .or_insert_with(|| self.definitions(&task.project));
            let def = exec.as_ref().and_then(|e| defs.get(&e.orchestration));
            let mut card = api::task_card(task, exec.as_ref(), def, &tasks, now);
            if let Some(workstreams) = card.workstreams.as_mut() {
                // A missing list leaves the brief alone rather than failing the board.
                workstreams.items = self
                    .workstreams_of(&task.project, &task.id)
                    .unwrap_or_default();
                for item in &mut workstreams.items {
                    item.project_name = tasks
                        .iter()
                        .find(|t| t.project == item.project)
                        .and_then(|t| t.project_name.clone())
                        .unwrap_or_default();
                }
            }
            cards.push(card);
        }
        Ok(cards)
    }

    fn create_task(&self, request: NewTaskRequest) -> ClientResult<TaskId> {
        let project = request.project.clone();
        let base = format!("/projects/{}/tasks", segment(project.as_str()));
        let task: ApiTask = self.post(
            &base,
            &json!({
                "title": request.title,
                "description": request.description,
                "success_criteria": request.criteria,
                "ticket_url": request.ticket,
            }),
        )?;
        lock(&self.task_projects).insert(task.id.clone(), project.clone());
        if let Some(dependency) = &request.depends_on {
            self.send(
                Method::PUT,
                &format!(
                    "{base}/{}/dependencies/{}",
                    segment(task.id.as_str()),
                    segment(dependency.as_str())
                ),
                None,
            )?;
        }
        match &request.launch {
            LaunchWhen::Now => {
                self.start_in(&project, &task.id, &request.options)?;
            }
            // The service starts it at that time; the task waits in "To do".
            LaunchWhen::At(at) => self.schedule(&project, &task.id, at, &request.options)?,
            LaunchWhen::Todo => {}
        }
        Ok(task.id)
    }

    fn task_fields(&self, task: &TaskId) -> ClientResult<TaskFields> {
        let detail = self.task_detail(task)?;
        Ok(TaskFields {
            project: detail.project,
            title: detail.title,
            description: detail.description,
            criteria: detail.success_criteria,
            // The form picks one dependency.
            depends_on: detail.depends_on.first().cloned(),
        })
    }

    fn update_task(&self, task: &TaskId, edit: TaskEdit) -> ClientResult<()> {
        let detail = self.task_detail(task)?;
        let base = format!(
            "/projects/{}/tasks/{}",
            segment(detail.project.as_str()),
            segment(task.as_str())
        );
        self.send(
            Method::PATCH,
            &base,
            Some(&json!({
                "title": edit.title,
                "description": edit.description,
                "success_criteria": edit.criteria,
            })),
        )?;
        // Align the dependencies on the choice of the form.
        for old in detail
            .depends_on
            .iter()
            .filter(|d| Some(*d) != edit.depends_on.as_ref())
        {
            self.send(
                Method::DELETE,
                &format!("{base}/dependencies/{}", segment(old.as_str())),
                None,
            )?;
        }
        if let Some(new) = edit
            .depends_on
            .as_ref()
            .filter(|d| !detail.depends_on.contains(d))
        {
            self.send(
                Method::PUT,
                &format!("{base}/dependencies/{}", segment(new.as_str())),
                None,
            )?;
        }
        Ok(())
    }

    fn start_execution(&self, task: &TaskId, options: LaunchOptions) -> ClientResult<ExecutionId> {
        let project = self.project_of(task)?;
        self.start_in(&project, task, &options)
    }

    fn closed_tasks(&self) -> ClientResult<Vec<ClosedTask>> {
        let kanban = self.get::<api::ApiKanban>("/kanban?include_closed=true")?;
        Ok(kanban.closed.iter().map(api::closed_task).collect())
    }

    fn close_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<Vec<ReleasedLine>> {
        let report: api::ApiCloseReport = self.post(
            &format!(
                "/projects/{}/tasks/{}/close",
                segment(project.as_str()),
                segment(task.as_str())
            ),
            &json!({}),
        )?;
        Ok(report.resources)
    }

    fn reopen_task(&self, project: &ProjectId, task: &TaskId) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!(
                "/projects/{}/tasks/{}/reopen",
                segment(project.as_str()),
                segment(task.as_str())
            ),
            Some(&json!({})),
        )?;
        Ok(())
    }

    fn reorder_todo(&self, project: &ProjectId, order: Vec<TaskId>) -> ClientResult<()> {
        self.send(
            Method::PUT,
            &format!("/projects/{}/todo-order", segment(project.as_str())),
            Some(&json!({ "tasks": order })),
        )?;
        Ok(())
    }

    fn execution(&self, task: &TaskId) -> ClientResult<Option<ExecutionView>> {
        let detail = self.task_detail(task)?;
        let Some(id) = detail.latest_execution else {
            return Ok(None);
        };
        self.view_of(&detail.project, &id).map(Some)
    }

    fn control(&self, execution: &ExecutionId, action: ControlAction) -> ClientResult<()> {
        let base = format!("/executions/{}", segment(execution.as_str()));
        let path = match action {
            ControlAction::Pause => format!("{base}/pause"),
            ControlAction::Resume => format!("{base}/resume"),
            // The service cancels the innermost running step.
            ControlAction::CancelStep => format!("{base}/steps/cancel"),
        };
        self.send(Method::POST, &path, None)?;
        self.forget(execution);
        Ok(())
    }

    fn send_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: OutgoingMessage,
    ) -> ClientResult<MessageDelivery> {
        let sent: api::ApiSent = self.post(
            &format!(
                "/executions/{}/sessions/{}/messages",
                segment(execution.as_str()),
                segment(agent)
            ),
            &api::message_body(&message),
        )?;
        Ok(sent.delivery)
    }

    fn sessions(&self, execution: &ExecutionId) -> ClientResult<Vec<AgentSession>> {
        let sessions: Vec<api::ApiSession> = self.get(&format!(
            "/executions/{}/sessions",
            segment(execution.as_str())
        ))?;
        Ok(sessions.into_iter().map(api::agent_session).collect())
    }

    fn transcript(&self, execution: &ExecutionId, agent: &str) -> ClientResult<AgentTranscript> {
        let transcript: api::ApiTranscript = self.get(&format!(
            "/executions/{}/sessions/{}/transcript",
            segment(execution.as_str()),
            segment(agent)
        ))?;
        Ok(api::agent_transcript(transcript))
    }

    fn log(&self, execution: &ExecutionId) -> ClientResult<Vec<LogEntry>> {
        self.read_journal(execution)?;
        Ok(lock(&self.logs)
            .get(execution)
            .map(|l| l.entries.clone())
            .unwrap_or_default())
    }

    fn diff(&self, execution: &ExecutionId) -> ClientResult<DiffData> {
        let text = self.send(
            Method::GET,
            &format!("/executions/{}/diff", segment(execution.as_str())),
            None,
        )?;
        Ok(api::parse_diff(&text))
    }

    fn artifact(&self, execution: &ExecutionId, name: &str) -> ClientResult<String> {
        let name: Vec<String> = name.split('/').map(segment).collect();
        self.send(
            Method::GET,
            &format!(
                "/executions/{}/artifacts/{}",
                segment(execution.as_str()),
                name.join("/")
            ),
            None,
        )
    }

    fn scratchpad(&self, execution: &ExecutionId) -> ClientResult<String> {
        match self.send(
            Method::GET,
            &format!("/executions/{}/scratchpad", segment(execution.as_str())),
            None,
        ) {
            // An older service has no such route: nothing to show.
            Err(ClientError::BadResponse(_)) => Ok(String::new()),
            other => other,
        }
    }

    fn inbox(&self) -> ClientResult<Vec<Decision>> {
        let inbox: api::ApiInbox = self.get("/inbox")?;
        let now = Timestamp::now();
        let mut decisions: Vec<Decision> = inbox
            .items
            .iter()
            .map(|item| api::decision(item, now))
            .collect();
        // The `ask_parent` questions tell who asked and why they reached the human.
        let mut parents: Vec<(ProjectId, TaskId)> = inbox
            .items
            .iter()
            .filter(|item| item.pending.kind == "ask_parent")
            .filter_map(|item| item.parent.as_ref())
            .map(|p| (p.project.clone(), p.task.clone()))
            .collect();
        parents.sort();
        parents.dedup();
        for (project, task) in parents {
            if let Ok(questions) = self.workstream_questions(&project, &task) {
                api::enrich_routed(&mut decisions, &questions);
            }
        }
        decisions.extend(
            inbox
                .proposals
                .iter()
                .map(|item| api::proposal_decision(item, now)),
        );
        decisions.extend(
            inbox
                .launches
                .iter()
                .map(|item| api::launch_decision(item, now)),
        );
        // Stuck tasks are urgent: they come first (the screen groups them anyway).
        let alerts = inbox
            .alerts
            .iter()
            .filter_map(|item| api::alert_decision(item, now));
        decisions.splice(0..0, alerts);
        Ok(decisions)
    }

    fn dismiss_alert(&self, alert: &RequestId) -> ClientResult<()> {
        match self.send(
            Method::POST,
            &format!("/alerts/{}/dismiss", segment(alert.as_str())),
            Some(&json!({})),
        ) {
            // Already gone (the cause went away, or dismissed elsewhere): nothing to do.
            Ok(_) | Err(ClientError::NotFound(_)) => Ok(()),
            Err(ClientError::Api { code, .. }) if code == "unknown_alert" => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn answer(&self, request: &RequestId, answer: AnswerRequest) -> ClientResult<()> {
        if let Some((path, body)) = api::proposal_call(request, &answer.answer) {
            self.send(Method::POST, &path, Some(&body))?;
            return Ok(());
        }
        let Some(body) = api::answer_body(&answer) else {
            // "Pause the task": the request stays waiting, the execution pauses.
            return self.pause_for(request);
        };
        self.send(
            Method::POST,
            &format!("/inbox/{}/answer", segment(request.as_str())),
            Some(&body),
        )?;
        Ok(())
    }

    fn review(&self, task: &TaskId) -> ClientResult<ReviewView> {
        let detail = self.task_detail(task)?;
        let id = detail
            .latest_execution
            .clone()
            .ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        let exec = self.api_execution(&id)?;
        let defs = self.definitions(&detail.project);
        let view = api::execution_view(&exec, defs.get(&exec.orchestration), Timestamp::now());
        let pending = exec.pending.iter().find(|p| p.kind == "review");
        let step = pending.map(|p| p.step.clone()).unwrap_or_else(|| {
            view.steps[view.current_step.min(view.steps.len().saturating_sub(1))]
                .id
                .clone()
        });
        let step_index = view.steps.iter().position(|s| s.id == step).unwrap_or(0);
        let summary_md = self
            .artifact(&id, "summary.md")
            .ok()
            .or_else(|| pending.and_then(|p| p.prompt.clone()))
            .unwrap_or_default();
        // The reviewer's verdict, when an agent submitted one.
        let verdict = api::verdict_artifact(&exec.artifacts)
            .and_then(|name| self.artifact(&id, &name).ok())
            .and_then(|json| api::parse_verdict(&json));
        let criteria = match &verdict {
            Some(v) if !v.criteria.is_empty() => v.criteria.clone(),
            _ => detail
                .success_criteria
                .iter()
                .map(|text| CriterionView {
                    text: text.clone(),
                    proof: Proof::ToVerify,
                    checked: false,
                    comment: None,
                })
                .collect(),
        };
        let worktrees = exec
            .workspace
            .iter()
            .flat_map(|w| &w.repos)
            .filter(|r| !r.workdir.is_empty())
            .map(|r| Worktree {
                repo: r.name.clone(),
                branch: r.branch.clone(),
                path: r.workdir.clone(),
            })
            .collect();
        Ok(ReviewView {
            task: task.clone(),
            execution: id.clone(),
            project: detail.project.clone(),
            title: detail.title.clone(),
            step,
            step_index,
            steps_total: view.steps.len(),
            summary_md,
            verdict,
            criteria,
            worktrees,
            rollback: view.checkpoints.last().cloned(),
            diff: self.diff(&id).unwrap_or_default(),
        })
    }

    fn orchestrations(&self) -> ClientResult<Vec<OrchestrationSummary>> {
        self.orchestrations_in(None)
    }

    fn orchestrations_in(
        &self,
        project: Option<&ProjectId>,
    ) -> ClientResult<Vec<OrchestrationSummary>> {
        let entries = self.catalog("orchestrations", project)?;
        let diagnostics: api::ApiDiagnostics =
            self.get("/catalog/diagnostics")
                .unwrap_or(api::ApiDiagnostics {
                    diagnostics: Vec::new(),
                });
        Ok(entries
            .iter()
            .map(|entry| {
                let valid = !diagnostics.diagnostics.iter().any(|d| {
                    d.severity == "error"
                        && d.path
                            .as_deref()
                            .is_some_and(|p| api::same_path(p, &entry.path))
                });
                // The service runs on this machine: show the file as written when readable.
                let yaml = std::fs::read_to_string(&entry.path).ok();
                api::orchestration_summary(entry, yaml, valid)
            })
            .collect())
    }

    fn agents(&self, project: Option<&ProjectId>) -> ClientResult<Vec<AgentDetail>> {
        let entries = self.catalog("agents", project)?;
        let lang = honeypot_i18n::current_locale();
        let diagnostics: api::ApiDiagnostics = self
            .get(&format!("/catalog/diagnostics?lang={lang}"))
            .unwrap_or(api::ApiDiagnostics {
                diagnostics: Vec::new(),
            });
        Ok(entries
            .iter()
            .map(|entry| api::agent_detail(entry, &diagnostics.diagnostics))
            .collect())
    }

    fn reload_catalog(&self) -> ClientResult<()> {
        self.post::<Value>("/catalog/reload", &json!({})).map(drop)
    }

    fn global_settings(&self) -> ClientResult<GlobalSettings> {
        self.get_global_settings()
    }

    fn save_global_settings(&self, settings: MachineSettings) -> ClientResult<GlobalSettings> {
        self.put_global_settings(&settings)
    }

    fn harness_health(&self) -> ClientResult<Vec<HarnessHealth>> {
        self.get_harness_health()
    }

    fn concierge(&self) -> ClientResult<Option<concierge::ConciergeView>> {
        self.get_concierge()
    }

    fn request_digest(&self) -> ClientResult<()> {
        self.post_digest()
    }

    fn create_concierge_agent(
        &self,
        draft: concierge::AgentDraft,
    ) -> ClientResult<concierge::ConciergeWrite> {
        self.post_concierge_agent(&draft)
    }

    fn update_concierge_agent(
        &self,
        patch: concierge::AgentPatch,
    ) -> ClientResult<concierge::ConciergeWrite> {
        self.put_concierge_agent(&patch)
    }

    fn concierge_settings(&self) -> ClientResult<concierge::ConciergeSettings> {
        self.get_concierge_settings()
    }

    fn save_concierge_settings(
        &self,
        settings: concierge::ConciergeSettings,
    ) -> ClientResult<concierge::ConciergeSettings> {
        self.put_concierge_settings(&settings)
    }

    fn project_settings(&self, project: &ProjectId) -> ClientResult<ProjectSettings> {
        let projects: Vec<ApiProject> = self.get("/projects")?;
        let found = projects
            .iter()
            .find(|p| &p.id == project)
            .ok_or_else(|| ClientError::NotFound(project.to_string()))?;
        let agents = self.catalog("agents", Some(project))?;
        Ok(api::project_settings(found, &agents))
    }

    fn chats(&self, project: &ProjectId) -> ClientResult<Vec<ChatSummary>> {
        let chats: Vec<api::ApiChat> =
            self.get(&format!("/projects/{}/chats", segment(project.as_str())))?;
        let now = Timestamp::now();
        Ok(chats.iter().map(|c| api::chat_summary(c, now)).collect())
    }

    fn chat(&self, chat: &ChatId) -> ClientResult<ChatDetail> {
        let detail: api::ApiChatDetail = self.get(&format!("/chats/{}", segment(chat.as_str())))?;
        Ok(api::chat_detail(detail, Timestamp::now()))
    }

    fn create_chat(&self, project: &ProjectId, options: NewChat) -> ClientResult<ChatId> {
        let path = format!("/projects/{}/chats", segment(project.as_str()));
        let mut body = api::new_chat_body(&options);
        // The agent (default: `chat`) chooses the harness; without one, Claude Code (§9).
        let chat: api::ApiChat = match self.post(&path, &body) {
            Err(ClientError::Api { code, .. }) if code == "harness_required" => {
                body["harness"] = json!("claude");
                self.post(&path, &body)?
            }
            other => other?,
        };
        Ok(chat.id)
    }

    fn stop_chat(&self, chat: &ChatId) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("/chats/{}/stop", segment(chat.as_str())),
            Some(&json!({})),
        )?;
        Ok(())
    }

    fn attachment(&self, source: &AttachmentSource, file: &str) -> ClientResult<Vec<u8>> {
        let path = attachment_path(source, file);
        let bytes = self.runtime.block_on(async {
            let response = self
                .http
                .get(self.url(&path))
                .bearer_auth(self.token())
                .send()
                .await
                .map_err(|e| ClientError::BadResponse(e.to_string()))?;
            let status = response.status();
            if !status.is_success() {
                let text = response.text().await.unwrap_or_default();
                return Err(api::error_from(status.as_u16(), &text));
            }
            response
                .bytes()
                .await
                .map_err(|e| ClientError::BadResponse(e.to_string()))
        })?;
        Ok(bytes.to_vec())
    }

    fn send_chat(&self, chat: &ChatId, message: OutgoingMessage) -> ClientResult<MessageDelivery> {
        let sent: api::ApiSent = self.post(
            &format!("/chats/{}/messages", segment(chat.as_str())),
            &api::message_body(&message),
        )?;
        Ok(sent.delivery)
    }

    fn answer_chat(&self, chat: &ChatId, request: &RequestId, allow: bool) -> ClientResult<()> {
        let decision = if allow { "allow_once" } else { "deny" };
        self.send(
            Method::POST,
            &format!(
                "/chats/{}/requests/{}/answer",
                segment(chat.as_str()),
                segment(request.as_str())
            ),
            Some(&json!({ "decision": decision })),
        )?;
        Ok(())
    }

    fn subscribe(&self) -> Receiver<ServiceEvent> {
        let (tx, rx) = channel();
        let fixed = self.fixed_token.clone();
        let file = self.token_file.clone();
        let token = move || fixed.clone().unwrap_or_else(|| read_token(file.as_ref()));
        self.runtime.spawn(ws::follow(
            self.base_url.clone(),
            token,
            tx,
            Backoff::default(),
        ));
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_follows_the_cli_rules() {
        let layout = DataLayout::new("C:/data");
        let found = ServiceAddress::resolve(None, None, None, None, Some(layout.clone()));
        assert_eq!(found.base_url, "http://127.0.0.1:7420");
        assert_eq!(found.token, None);
        assert_eq!(found.token_file, Some(layout.api_token_file()));

        let env = ServiceAddress::resolve(
            None,
            None,
            Some("9001".into()),
            Some(PathBuf::from("D:/hp")),
            Some(layout),
        );
        assert_eq!(env.base_url, "http://127.0.0.1:9001");
        assert_eq!(
            env.token_file,
            Some(DataLayout::new("D:/hp").api_token_file())
        );

        let flags = ServiceAddress::resolve(
            Some("http://localhost:1234/".into()),
            Some("secret".into()),
            Some("9001".into()),
            None,
            None,
        );
        assert_eq!(flags.base_url, "http://localhost:1234");
        assert_eq!(flags.token.as_deref(), Some("secret"));
    }

    #[test]
    fn attachments_are_read_from_their_conversation() {
        let chat = AttachmentSource::Chat(ChatId::from("c1"));
        assert_eq!(
            attachment_path(&chat, "a b.png"),
            "/chats/c1/attachments/a%20b.png"
        );
        let exec = AttachmentSource::Execution(ExecutionId::from("e1"));
        assert_eq!(
            attachment_path(&exec, "x.png"),
            "/executions/e1/attachments/x.png"
        );
    }

    #[test]
    fn segments_are_percent_encoded() {
        assert_eq!(segment("t-1_a.b"), "t-1_a.b");
        assert_eq!(segment("a b/c"), "a%20b%2Fc");
    }

    #[test]
    fn unreachable_service_is_unavailable() {
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let client = HttpClient::new(ServiceAddress {
            base_url: format!("http://127.0.0.1:{port}"),
            token: Some("t".into()),
            token_file: None,
        });
        assert!(matches!(
            client.projects(),
            Err(ClientError::Unavailable(_))
        ));
    }
}
