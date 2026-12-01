//! STUB: HTTP + WebSocket client of the HoneyPot service. NOT IMPLEMENTED YET.
//!
//! TODO (after the service API lands):
//! - base URL `http://127.0.0.1:7420`, header `Authorization: Bearer <token>` (token read from
//!   the data folder or passed with `--token`);
//! - map every method below to its endpoint, and the API types onto the DTOs of `client/mod.rs`;
//! - `subscribe`: WebSocket event stream, reconnect with backoff, push `ServiceEvent`s into the
//!   returned channel (and `Changed` after each reconnect);
//! - run the blocking calls off the UI thread (background executor) or cache results in the
//!   `Store`;
//! - decide which crate does HTTP (the workspace pins its dependencies in `src/Cargo.toml`;
//!   this crate has its own workspace, so pin an exact version here and say why).
//!
//! Until then every call returns [`ClientError::NotImplemented`] and the UI shows the error
//! banner. Run the app with `--mock` (the default) to see the screens.

use std::sync::mpsc::{Receiver, channel};

use honeypot_core::{ChatId, ExecutionId, ProjectId, RequestId, TaskId};

use super::*;

#[allow(dead_code)] // read once the endpoints are written
pub struct HttpClient {
    pub base_url: String,
    pub token: String,
}

impl HttpClient {
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            token: token.into(),
        }
    }
}

fn nyi<T>(endpoint: &'static str) -> ClientResult<T> {
    Err(ClientError::NotImplemented(endpoint))
}

impl ServiceClient for HttpClient {
    fn projects(&self) -> ClientResult<Vec<ProjectSummary>> {
        nyi("GET /projects")
    }
    fn counters(&self) -> ClientResult<Counters> {
        nyi("GET /counters")
    }
    fn kanban(&self) -> ClientResult<Vec<TaskCard>> {
        nyi("GET /tasks")
    }
    fn create_task(&self, _request: NewTaskRequest) -> ClientResult<TaskId> {
        nyi("POST /tasks")
    }
    fn start_execution(
        &self,
        _task: &TaskId,
        _options: LaunchOptions,
    ) -> ClientResult<ExecutionId> {
        nyi("POST /tasks/{id}/executions")
    }
    fn reorder_todo(&self, _project: &ProjectId, _order: Vec<TaskId>) -> ClientResult<()> {
        nyi("PUT /projects/{id}/todo-order")
    }
    fn execution(&self, _task: &TaskId) -> ClientResult<Option<ExecutionView>> {
        nyi("GET /tasks/{id}/execution")
    }
    fn control(&self, _execution: &ExecutionId, _action: ControlAction) -> ClientResult<()> {
        nyi("POST /executions/{id}/control")
    }
    fn send_message(
        &self,
        _execution: &ExecutionId,
        _agent: &str,
        _text: &str,
    ) -> ClientResult<()> {
        nyi("POST /executions/{id}/messages")
    }
    fn log(&self, _execution: &ExecutionId) -> ClientResult<Vec<LogEntry>> {
        nyi("GET /executions/{id}/log")
    }
    fn diff(&self, _execution: &ExecutionId) -> ClientResult<DiffData> {
        nyi("GET /executions/{id}/diff")
    }
    fn artifact(&self, _execution: &ExecutionId, _name: &str) -> ClientResult<String> {
        nyi("GET /executions/{id}/artifacts/{name}")
    }
    fn scratchpad(&self, _execution: &ExecutionId) -> ClientResult<String> {
        nyi("GET /executions/{id}/scratchpad")
    }
    fn inbox(&self) -> ClientResult<Vec<Decision>> {
        nyi("GET /inbox")
    }
    fn answer(&self, _request: &RequestId, _answer: AnswerRequest) -> ClientResult<()> {
        nyi("POST /inbox/{id}/answer")
    }
    fn review(&self, _task: &TaskId) -> ClientResult<ReviewView> {
        nyi("GET /tasks/{id}/review")
    }
    fn orchestrations(&self) -> ClientResult<Vec<OrchestrationSummary>> {
        nyi("GET /orchestrations")
    }
    fn project_settings(&self, _project: &ProjectId) -> ClientResult<ProjectSettings> {
        nyi("GET /projects/{id}/settings")
    }
    fn chats(&self, _project: &ProjectId) -> ClientResult<Vec<ChatSummary>> {
        nyi("GET /projects/{id}/chats")
    }
    fn chat(&self, _chat: &ChatId) -> ClientResult<ChatDetail> {
        nyi("GET /chats/{id}")
    }
    fn create_chat(&self, _project: &ProjectId, _agent: &str) -> ClientResult<ChatId> {
        nyi("POST /projects/{id}/chats")
    }
    fn send_chat(&self, _chat: &ChatId, _agent: &str, _text: &str) -> ClientResult<()> {
        nyi("POST /chats/{id}/messages")
    }
    fn subscribe(&self) -> Receiver<ServiceEvent> {
        // TODO: WebSocket stream. The sender is dropped: the receiver just stays empty.
        let (_tx, rx) = channel();
        rx
    }
}
