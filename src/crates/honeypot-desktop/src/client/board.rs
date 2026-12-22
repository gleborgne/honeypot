//! The tasks as units of work: the board, the thread of a task, its agents, its documents.
//!
//! The DTOs read the service JSON as is (`honeypot-service/API.md`, routes under `/tasks`): a
//! task may have no project, or several. [`BoardClient`] is a supertrait of
//! [`super::ServiceClient`]; the HTTP and cached implementations live here, the demo one in
//! `mock/board.rs`.

use std::collections::BTreeMap;

use honeypot_core::projection::ThreadEntry;
use honeypot_core::{
    Actor, AgentRef, AgentRunStatus, DocumentKind, ExecutionId, ExecutionStatus, ItemCounts,
    ItemStatus, KanbanColumn, Progress, ProjectId, RequestId, TaskId,
};
use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, MessageDelivery, OutgoingMessage, api};

// ---------------------------------------------------------------- the board

/// A task with its live counters.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BoardTask {
    pub id: TaskId,
    /// Every linked project, the main one first. Empty: a task without a project.
    #[serde(default)]
    pub projects: Vec<ProjectId>,
    /// Human name of the main project.
    #[serde(default)]
    pub project_name: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    #[serde(default)]
    pub ticket_url: Option<String>,
    #[serde(default)]
    pub depends_on: Vec<TaskId>,
    #[serde(default)]
    pub blocked: bool,
    pub column: KanbanColumn,
    #[serde(default)]
    pub latest_execution: Option<ExecutionId>,
    #[serde(default)]
    pub status: Option<ExecutionStatus>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Place in the order chosen by the human (0 = first).
    #[serde(default)]
    pub todo_rank: Option<usize>,
    #[serde(default)]
    pub scheduled: Option<Scheduled>,
    #[serde(default)]
    pub closed_at: Option<Timestamp>,
    #[serde(default)]
    pub documents: DocumentsBrief,
    /// Items of the plans, or steps of the running recipe; `None` when nothing says it.
    #[serde(default)]
    pub progress: Option<TaskProgress>,
    /// Agents at work, over all the runs.
    #[serde(default)]
    pub agents: usize,
    /// Worktrees the task still holds.
    #[serde(default)]
    pub worktrees: usize,
    /// What an agent says it does now.
    #[serde(default)]
    pub doing: Option<Doing>,
    /// Only in the answer for one task.
    #[serde(default)]
    pub executions: Vec<TaskRun>,
}

impl BoardTask {
    /// The main project.
    pub fn project(&self) -> Option<&ProjectId> {
        self.projects.first()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Scheduled {
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct DocumentsBrief {
    pub count: usize,
    pub items: ItemCounts,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct TaskProgress {
    pub done: usize,
    pub total: usize,
    /// The running step of a recipe; `None` when the numbers count plan items.
    #[serde(default)]
    pub current: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Doing {
    pub execution: ExecutionId,
    pub agent: String,
    pub text: String,
}

/// A run of a task, oldest first in [`BoardTask::executions`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TaskRun {
    pub id: ExecutionId,
    pub project: ProjectId,
    #[serde(default)]
    pub orchestration: String,
    #[serde(default)]
    pub status: Option<ExecutionStatus>,
    pub created_at: Timestamp,
    /// The agent that started it; `None` for a run of the human.
    #[serde(default)]
    pub origin: Option<RunParent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RunParent {
    pub execution: ExecutionId,
    pub agent: String,
    #[serde(default)]
    pub title: String,
}

/// A new task. Nothing starts: [`super::ServiceClient::start_execution`] does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewTask {
    pub title: String,
    pub description: String,
    pub projects: Vec<ProjectId>,
}

/// The fields to change; `None` leaves one as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskChange {
    pub title: Option<String>,
    pub description: Option<String>,
    pub criteria: Option<Vec<String>>,
}

// ---------------------------------------------------------------- the thread

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct TaskThread {
    /// Oldest first.
    #[serde(default)]
    pub entries: Vec<ThreadEntry>,
    #[serde(default)]
    pub total: usize,
    /// Who gets a message written now; `None` when nobody works.
    #[serde(default)]
    pub recipient: Option<AgentRef>,
    /// The concierge reads the messages first.
    #[serde(default)]
    pub concierge: bool,
    /// The questions the concierge looks at now, and until when.
    #[serde(default)]
    pub held: BTreeMap<RequestId, Timestamp>,
}

impl TaskThread {
    /// Someone reads what the human writes.
    pub fn can_write(&self) -> bool {
        self.concierge || self.recipient.is_some()
    }
}

/// What became of a message written to a task.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Written {
    /// `None`: the concierge reads it first.
    #[serde(default)]
    pub to: Option<AgentRef>,
    /// The question it answered.
    #[serde(default)]
    pub answered: Option<RequestId>,
    pub delivery: MessageDelivery,
}

// ---------------------------------------------------------------- the agents

/// The agents of one run.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct RunAgents {
    pub execution: ExecutionId,
    #[serde(default)]
    pub live: bool,
    #[serde(default)]
    pub agents: Vec<TaskAgent>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaskAgent {
    pub id: String,
    /// Name of its definition.
    pub name: String,
    #[serde(default)]
    pub step: Option<String>,
    pub role: honeypot_core::AgentRole,
    pub status: AgentRunStatus,
    #[serde(default)]
    pub repo: Option<String>,
    /// The agent that created it.
    #[serde(default)]
    pub parent: Option<String>,
    /// Short name its parent gave it.
    #[serde(default)]
    pub label: Option<String>,
    /// Named worktree it works in; `None`: the workspace of the run.
    #[serde(default)]
    pub worktree: Option<String>,
    #[serde(default)]
    pub progress: Option<Progress>,
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub last_activity_at: Option<Timestamp>,
}

impl TaskAgent {
    /// What the screens call it.
    pub fn title(&self) -> &str {
        self.label
            .as_deref()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or(&self.id)
    }
}

// ---------------------------------------------------------------- the documents

/// Who did something, with what the screens need to name them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Author {
    #[serde(flatten)]
    pub actor: Actor,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DocumentSummary {
    pub name: String,
    pub kind: DocumentKind,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    pub version: u32,
    pub author: Author,
    pub updated_by: Author,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[serde(default)]
    pub counts: ItemCounts,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DocumentDetail {
    #[serde(flatten)]
    pub summary: DocumentSummary,
    /// The version of `text`.
    pub shown_version: u32,
    /// Markdown.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub items: Vec<DocumentItem>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DocumentItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub severity: Option<String>,
    pub status: ItemStatus,
    /// The agent in charge.
    #[serde(default)]
    pub agent: Option<Author>,
    #[serde(default)]
    pub done_by: Option<Author>,
    #[serde(default)]
    pub log: Vec<ItemLog>,
    pub updated_at: Timestamp,
    /// What the document says about it (Markdown).
    #[serde(default)]
    pub section: Option<String>,
}

/// A status change, a comment, or both.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ItemLog {
    pub at: Timestamp,
    pub by: Author,
    #[serde(default)]
    pub status: Option<ItemStatus>,
    #[serde(default)]
    pub text: Option<String>,
}

/// What the agents wrote for each other about one topic.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TaskNote {
    pub topic: String,
    #[serde(default)]
    pub updated_at: Option<Timestamp>,
    #[serde(default)]
    pub text: String,
}

// ---------------------------------------------------------------- the deletion

/// What the deletion of a task would lose.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DeletionPreview {
    /// Sent back to confirm: it changes with the work at risk.
    pub token: String,
    pub needs_confirmation: bool,
    #[serde(default)]
    pub running: Vec<TaskRun>,
    #[serde(default)]
    pub at_risk: Vec<WorkAtRisk>,
    #[serde(default)]
    pub pull_requests: Vec<String>,
    #[serde(default)]
    pub files: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskKind {
    UncommittedFiles,
    UnmergedCommits,
    /// The state of the folder could not be read.
    #[serde(other)]
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WorkAtRisk {
    #[serde(default)]
    pub repo: String,
    pub kind: RiskKind,
    /// The folder or the branch.
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub count: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DeletionReport {
    /// The folder that could not be removed; the service tries again at its next start.
    #[serde(default)]
    pub leftover: Option<String>,
}

// ---------------------------------------------------------------- the trait

fn unknown<T>() -> ClientResult<T> {
    Err(ClientError::NotFound("tasks".into()))
}

/// The calls on tasks, whatever their projects. Defaults answer "not found" (test clients).
pub trait BoardClient {
    /// Every task, the closed ones included.
    fn board(&self) -> ClientResult<Vec<BoardTask>> {
        Ok(Vec::new())
    }
    /// One task, with its runs.
    fn board_task(&self, _task: &TaskId) -> ClientResult<BoardTask> {
        unknown()
    }
    fn add_task(&self, _new: NewTask) -> ClientResult<TaskId> {
        unknown()
    }
    fn change_task(&self, _task: &TaskId, _change: TaskChange) -> ClientResult<()> {
        unknown()
    }
    /// Makes a task of a proposal, as the agent wrote it, and gives its id.
    fn accept_proposal(&self, _proposal: &RequestId) -> ClientResult<TaskId> {
        unknown()
    }
    /// Replaces the linked projects.
    fn link_projects(&self, _task: &TaskId, _projects: Vec<ProjectId>) -> ClientResult<()> {
        unknown()
    }
    /// Sets the order of the tasks not started.
    fn order_tasks(&self, _tasks: Vec<TaskId>) -> ClientResult<()> {
        unknown()
    }
    /// Plans the launch of a task; `at` as the human typed it (`09:00`, `2026-12-02 09:00`).
    fn schedule_task(
        &self,
        _task: &TaskId,
        _at: &str,
        _options: super::LaunchOptions,
    ) -> ClientResult<()> {
        unknown()
    }
    fn unschedule_task(&self, _task: &TaskId) -> ClientResult<()> {
        unknown()
    }
    /// `task` waits for the end of `on`.
    fn add_dependency(&self, _task: &TaskId, _on: &TaskId) -> ClientResult<()> {
        unknown()
    }
    fn remove_dependency(&self, _task: &TaskId, _on: &TaskId) -> ClientResult<()> {
        unknown()
    }
    fn deletion_preview(&self, _task: &TaskId) -> ClientResult<DeletionPreview> {
        unknown()
    }
    /// Deletes the task and its folder. `token`: of the preview the human accepted. The
    /// service refuses with `deletion_unconfirmed` when the work at risk changed since.
    fn delete_task(&self, _task: &TaskId, _token: &str) -> ClientResult<DeletionReport> {
        unknown()
    }

    fn thread(&self, _task: &TaskId) -> ClientResult<TaskThread> {
        unknown()
    }
    /// Writes to the task; `to` picks an agent, else HoneyPot chooses who reads it.
    fn write_to_task(
        &self,
        _task: &TaskId,
        _message: OutgoingMessage,
        _to: Option<AgentRef>,
    ) -> ClientResult<Written> {
        unknown()
    }
    /// The agents of every run, oldest run first.
    fn task_agents(&self, _task: &TaskId) -> ClientResult<Vec<RunAgents>> {
        unknown()
    }

    fn documents(&self, _task: &TaskId) -> ClientResult<Vec<DocumentSummary>> {
        unknown()
    }
    fn document(&self, _task: &TaskId, _name: &str) -> ClientResult<DocumentDetail> {
        unknown()
    }
    /// The human decides about an item. Dropping one needs a reason.
    fn set_item(
        &self,
        _task: &TaskId,
        _document: &str,
        _item: &str,
        _status: ItemStatus,
        _note: Option<String>,
    ) -> ClientResult<()> {
        unknown()
    }
    fn comment_item(
        &self,
        _task: &TaskId,
        _document: &str,
        _item: &str,
        _text: &str,
    ) -> ClientResult<()> {
        unknown()
    }
    fn notes(&self, _task: &TaskId) -> ClientResult<Vec<TaskNote>> {
        unknown()
    }
}

// ---------------------------------------------------------------- HTTP

fn task_path(task: &TaskId) -> String {
    format!("/tasks/{}", segment(task.as_str()))
}

fn item_path(task: &TaskId, document: &str, item: &str) -> String {
    format!(
        "{}/documents/{}/items/{}",
        task_path(task),
        segment(document),
        segment(item)
    )
}

/// How many thread entries a screen shows; what waits for the human comes whatever its age.
const THREAD_LIMIT: usize = 300;

#[derive(Deserialize)]
struct Created {
    id: TaskId,
}

#[derive(Deserialize)]
struct Accepted {
    task: TaskId,
}

fn parse<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

impl BoardClient for HttpClient {
    fn board(&self) -> ClientResult<Vec<BoardTask>> {
        self.get("/tasks?include_closed=true")
    }

    fn board_task(&self, task: &TaskId) -> ClientResult<BoardTask> {
        self.get(&task_path(task))
    }

    fn add_task(&self, new: NewTask) -> ClientResult<TaskId> {
        let body = json!({
            "title": new.title,
            "description": new.description,
            "projects": new.projects,
        });
        let text = self.send(Method::POST, "/tasks", Some(&body))?;
        Ok(parse::<Created>(&text)?.id)
    }

    fn change_task(&self, task: &TaskId, change: TaskChange) -> ClientResult<()> {
        let mut body = serde_json::Map::new();
        if let Some(title) = change.title {
            body.insert("title".into(), json!(title));
        }
        if let Some(description) = change.description {
            body.insert("description".into(), json!(description));
        }
        if let Some(criteria) = change.criteria {
            body.insert("success_criteria".into(), json!(criteria));
        }
        self.send(Method::PATCH, &task_path(task), Some(&body.into()))?;
        Ok(())
    }

    fn accept_proposal(&self, proposal: &RequestId) -> ClientResult<TaskId> {
        let path = format!("/proposals/{}/accept", segment(proposal.as_str()));
        let text = self.send(Method::POST, &path, Some(&json!({})))?;
        Ok(parse::<Accepted>(&text)?.task)
    }

    fn link_projects(&self, task: &TaskId, projects: Vec<ProjectId>) -> ClientResult<()> {
        self.send(
            Method::PUT,
            &format!("{}/projects", task_path(task)),
            Some(&json!({ "projects": projects })),
        )?;
        Ok(())
    }

    fn order_tasks(&self, tasks: Vec<TaskId>) -> ClientResult<()> {
        self.send(Method::PUT, "/todo-order", Some(&json!({ "tasks": tasks })))?;
        Ok(())
    }

    fn schedule_task(
        &self,
        task: &TaskId,
        at: &str,
        options: super::LaunchOptions,
    ) -> ClientResult<()> {
        self.schedule(task, at, &options)
    }

    fn unschedule_task(&self, task: &TaskId) -> ClientResult<()> {
        self.send(
            Method::DELETE,
            &format!("{}/schedule", task_path(task)),
            None,
        )?;
        Ok(())
    }

    fn add_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        let path = format!("{}/dependencies/{}", task_path(task), segment(on.as_str()));
        self.send(Method::PUT, &path, None)?;
        Ok(())
    }

    fn remove_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        let path = format!("{}/dependencies/{}", task_path(task), segment(on.as_str()));
        self.send(Method::DELETE, &path, None)?;
        Ok(())
    }

    fn deletion_preview(&self, task: &TaskId) -> ClientResult<DeletionPreview> {
        self.get(&format!("{}/deletion", task_path(task)))
    }

    fn delete_task(&self, task: &TaskId, token: &str) -> ClientResult<DeletionReport> {
        let path = format!("{}?confirm={}", task_path(task), segment(token));
        parse(&self.send(Method::DELETE, &path, None)?)
    }

    fn thread(&self, task: &TaskId) -> ClientResult<TaskThread> {
        self.get(&format!("{}/thread?limit={THREAD_LIMIT}", task_path(task)))
    }

    fn write_to_task(
        &self,
        task: &TaskId,
        message: OutgoingMessage,
        to: Option<AgentRef>,
    ) -> ClientResult<Written> {
        let mut body = api::message_body(&message);
        if let Some(to) = to {
            body["to"] = json!(to);
        }
        let path = format!("{}/messages", task_path(task));
        parse(&self.send(Method::POST, &path, Some(&body))?)
    }

    fn task_agents(&self, task: &TaskId) -> ClientResult<Vec<RunAgents>> {
        self.get(&format!("{}/agents", task_path(task)))
    }

    fn documents(&self, task: &TaskId) -> ClientResult<Vec<DocumentSummary>> {
        self.get(&format!("{}/documents", task_path(task)))
    }

    fn document(&self, task: &TaskId, name: &str) -> ClientResult<DocumentDetail> {
        self.get(&format!("{}/documents/{}", task_path(task), segment(name)))
    }

    fn set_item(
        &self,
        task: &TaskId,
        document: &str,
        item: &str,
        status: ItemStatus,
        note: Option<String>,
    ) -> ClientResult<()> {
        self.send(
            Method::POST,
            &item_path(task, document, item),
            Some(&json!({ "status": status, "note": note })),
        )?;
        Ok(())
    }

    fn comment_item(
        &self,
        task: &TaskId,
        document: &str,
        item: &str,
        text: &str,
    ) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("{}/comments", item_path(task, document, item)),
            Some(&json!({ "text": text })),
        )?;
        Ok(())
    }

    fn notes(&self, task: &TaskId) -> ClientResult<Vec<TaskNote>> {
        self.get(&format!("{}/notes", task_path(task)))
    }
}

// ---------------------------------------------------------------- cache

/// Reads a value of the cache; the last argument is a variant of [`Value`].
macro_rules! cached {
    ($client:expr, $key:expr, $variant:ident) => {
        $client.read($key, |v| match v {
            Value::$variant(x) => Some(x.clone()),
            _ => None,
        })
    };
}

impl BoardClient for CachedClient {
    fn board(&self) -> ClientResult<Vec<BoardTask>> {
        cached!(self, Key::Board, Board)
    }

    fn board_task(&self, task: &TaskId) -> ClientResult<BoardTask> {
        cached!(self, Key::BoardTask(task.clone()), BoardTask).map(|t| *t)
    }

    fn add_task(&self, new: NewTask) -> ClientResult<TaskId> {
        self.wrote(self.inner().add_task(new))
    }

    fn change_task(&self, task: &TaskId, change: TaskChange) -> ClientResult<()> {
        self.wrote(self.inner().change_task(task, change))
    }

    fn accept_proposal(&self, proposal: &RequestId) -> ClientResult<TaskId> {
        self.wrote(self.inner().accept_proposal(proposal))
    }

    fn link_projects(&self, task: &TaskId, projects: Vec<ProjectId>) -> ClientResult<()> {
        self.wrote(self.inner().link_projects(task, projects))
    }

    fn order_tasks(&self, tasks: Vec<TaskId>) -> ClientResult<()> {
        self.wrote(self.inner().order_tasks(tasks))
    }

    fn schedule_task(
        &self,
        task: &TaskId,
        at: &str,
        options: super::LaunchOptions,
    ) -> ClientResult<()> {
        self.wrote(self.inner().schedule_task(task, at, options))
    }

    fn unschedule_task(&self, task: &TaskId) -> ClientResult<()> {
        self.wrote(self.inner().unschedule_task(task))
    }

    fn add_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        self.wrote(self.inner().add_dependency(task, on))
    }

    fn remove_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        self.wrote(self.inner().remove_dependency(task, on))
    }

    /// Always fresh: the human decides on it (call it off the UI thread).
    fn deletion_preview(&self, task: &TaskId) -> ClientResult<DeletionPreview> {
        self.inner().deletion_preview(task)
    }

    fn delete_task(&self, task: &TaskId, token: &str) -> ClientResult<DeletionReport> {
        self.wrote(self.inner().delete_task(task, token))
    }

    fn thread(&self, task: &TaskId) -> ClientResult<TaskThread> {
        cached!(self, Key::Thread(task.clone()), Thread).map(|t| *t)
    }

    fn write_to_task(
        &self,
        task: &TaskId,
        message: OutgoingMessage,
        to: Option<AgentRef>,
    ) -> ClientResult<Written> {
        self.wrote(self.inner().write_to_task(task, message, to))
    }

    fn task_agents(&self, task: &TaskId) -> ClientResult<Vec<RunAgents>> {
        cached!(self, Key::TaskAgents(task.clone()), TaskAgents)
    }

    fn documents(&self, task: &TaskId) -> ClientResult<Vec<DocumentSummary>> {
        cached!(self, Key::Documents(task.clone()), Documents)
    }

    fn document(&self, task: &TaskId, name: &str) -> ClientResult<DocumentDetail> {
        cached!(self, Key::Document(task.clone(), name.to_owned()), Document).map(|d| *d)
    }

    fn set_item(
        &self,
        task: &TaskId,
        document: &str,
        item: &str,
        status: ItemStatus,
        note: Option<String>,
    ) -> ClientResult<()> {
        self.wrote(self.inner().set_item(task, document, item, status, note))
    }

    fn comment_item(
        &self,
        task: &TaskId,
        document: &str,
        item: &str,
        text: &str,
    ) -> ClientResult<()> {
        self.wrote(self.inner().comment_item(task, document, item, text))
    }

    fn notes(&self, task: &TaskId) -> ClientResult<Vec<TaskNote>> {
        cached!(self, Key::Notes(task.clone()), Notes)
    }
}

#[cfg(test)]
mod tests {
    use honeypot_core::projection::ThreadItem;

    use super::*;

    #[test]
    fn a_task_without_a_project_reads() {
        let task: BoardTask = serde_json::from_str(
            r#"{"id":"t1","project":null,"projects":[],"project_name":null,"title":"Audit",
                "column":"in_progress","status":"running","latest_execution":"e1",
                "created_at":"2026-12-01T08:00:00Z","updated_at":"2026-12-01T09:00:00Z",
                "documents":{"count":1,"items":{"total":9,"todo":2,"doing":1,"done":2,"verified":3,"dropped":1}},
                "progress":{"done":6,"total":9,"current":null},"agents":3,"worktrees":2,
                "doing":{"execution":"e1","agent":"lead-1","text":"Lit le code"}}"#,
        )
        .unwrap();
        assert_eq!(task.project(), None);
        assert_eq!(task.progress.unwrap().done, 6);
        assert_eq!(task.documents.items.verified, 3);
    }

    #[test]
    fn a_thread_reads_with_what_the_concierge_holds() {
        let thread: TaskThread = serde_json::from_str(
            r#"{"entries":[{"id":"task:1","ts":"2026-12-01T08:00:00Z","kind":"task_created"},
                {"id":"e1:4","ts":"2026-12-01T08:01:00Z","kind":"message","from":{"by":"concierge"},
                 "to":{"execution":"e1","agent":"dev-1"},"text":"Oui.","delivered":true}],
                "total":2,"recipient":null,"concierge":true,"held":{"r1":"2026-12-01T08:05:00Z"}}"#,
        )
        .unwrap();
        assert!(thread.can_write());
        assert!(thread.held.contains_key(&RequestId::from("r1")));
        assert!(matches!(
            &thread.entries[1].item,
            ThreadItem::Message {
                from: Actor::Concierge,
                ..
            }
        ));
    }

    #[test]
    fn an_author_reads_flat() {
        let author: Author = serde_json::from_str(
            r#"{"by":"agent","execution":"e1","agent":"dev-1","name":"dev","live":true}"#,
        )
        .unwrap();
        assert_eq!(author.actor.agent().unwrap().agent, "dev-1");
        assert!(author.live);
    }

    #[test]
    fn an_unknown_risk_reads_as_unreadable() {
        let risk: WorkAtRisk =
            serde_json::from_str(r#"{"repo":"api","kind":"new_kind","target":"x","count":null}"#)
                .unwrap();
        assert_eq!(risk.kind, RiskKind::Unreadable);
    }
}
