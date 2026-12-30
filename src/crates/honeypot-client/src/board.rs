//! The tasks as units of work: the board, the thread of a task, its agents, its documents.
//!
//! The DTOs read the service JSON as is (`honeypot-service/API.md`, routes under `/tasks`): a
//! task may have no project, or several. [`BoardClient`] is a supertrait of
//! [`super::ServiceClient`]; the HTTP and cached implementations live here, the demo one in
//! `mock/board.rs`.

use std::collections::BTreeMap;

use honeypot_core::projection::{AccountsInUse, ThreadEntry};
use honeypot_core::{
    Actor, AgentRef, AgentRunStatus, DocumentKind, ExecutionId, ExecutionStatus, GroupId,
    ItemCounts, ItemStatus, KanbanColumn, PlanStep, Progress, ProjectId, RequestId, TaskId,
};
use jiff::Timestamp;
use serde::Deserialize;

use super::{ClientError, ClientResult, Links, MessageDelivery, OutgoingMessage, ReviewWords};

mod cached;
mod http;

/// A task with its live counters.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BoardTask {
    #[serde(default)]
    pub recap: Option<honeypot_core::projection::Recap>,
    #[serde(default)]
    pub edition: honeypot_core::edition::Edition,
    #[serde(default)]
    pub points: Vec<honeypot_core::projection::PointView>,
    pub id: TaskId,
    /// Every project it covers, the main one first. Empty: a task without a project.
    #[serde(default)]
    pub projects: Vec<ProjectId>,
    /// The projects linked one by one; the others come from the groups.
    #[serde(default)]
    pub own_projects: Vec<ProjectId>,
    /// The linked groups.
    #[serde(default)]
    pub groups: Vec<GroupId>,
    /// Their names, in the same order.
    #[serde(default)]
    pub group_names: Vec<String>,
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
    /// When the run that says where it stands ended. An older service does not say it.
    #[serde(default)]
    pub ended_at: Option<Timestamp>,
    /// Place in the order chosen by the human (0 = first).
    #[serde(default)]
    pub todo_rank: Option<usize>,
    #[serde(default)]
    pub scheduled: Option<Scheduled>,
    #[serde(default)]
    pub closed_at: Option<Timestamp>,
    /// When the human put it aside (older services: nothing).
    #[serde(default)]
    pub snoozed_at: Option<Timestamp>,
    /// When it comes back by itself; `None`: only when they act on it.
    #[serde(default)]
    pub snoozed_until: Option<Timestamp>,
    /// When the human pinned it.
    #[serde(default)]
    pub pinned_at: Option<Timestamp>,
    #[serde(default)]
    pub documents: DocumentsBrief,
    #[serde(default)]
    pub document_names: Vec<DocumentName>,
    /// Every branch its runs worked on, also once it is closed.
    #[serde(default)]
    pub branches: Vec<String>,
    /// Items of the plans, or steps of the running recipe or of the agent that works alone;
    /// `None` when nothing says it.
    #[serde(default)]
    pub progress: Option<TaskProgress>,
    /// Agents at work, over all the runs.
    #[serde(default)]
    pub agents: usize,
    /// Worktrees the task still holds.
    #[serde(default)]
    pub worktrees: usize,
    /// The same, one for each repository (older services: nothing).
    #[serde(default)]
    pub worktree_list: Vec<TaskWorktree>,
    /// What an agent says it does now.
    #[serde(default)]
    pub doing: Option<Doing>,
    /// What the task shows from outside (older services: nothing).
    #[serde(default)]
    pub glance: honeypot_core::projection::TaskGlance,
    /// The last review by an agent. [`Self::column`] already follows it.
    #[serde(default)]
    pub agent_review: Option<Box<honeypot_core::agent_review::AgentReview>>,
    /// Only in the answer for one task.
    #[serde(default)]
    pub executions: Vec<TaskRun>,
}

impl BoardTask {
    /// The main project.
    pub fn project(&self) -> Option<&ProjectId> {
        self.projects.first()
    }

    /// What the human linked to it.
    pub fn links(&self) -> Links {
        Links {
            projects: self.own_projects.clone(),
            groups: self.groups.clone(),
        }
    }
}

/// A worktree the task still holds, for one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct TaskWorktree {
    /// The name an agent gave it; `None` for the one of the run itself.
    #[serde(default)]
    pub name: Option<String>,
    pub repo: String,
    #[serde(default)]
    pub branch: Option<String>,
    pub path: String,
    /// The agents at work in it.
    #[serde(default)]
    pub agents: Vec<WorktreeAgent>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct WorktreeAgent {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
}

impl TaskWorktree {
    /// What the screens call its agents.
    pub fn agent_titles(&self) -> Vec<String> {
        let title = |a: &WorktreeAgent| agent_title(a.label.as_deref(), &a.id);
        self.agents.iter().map(title).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Scheduled {
    pub at: Timestamp,
}

/// A document of a task, to find it and open it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DocumentName {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub execution: Option<honeypot_core::ExecutionId>,
    #[serde(default)]
    pub conclusion: String,
    pub name: String,
    pub title: String,
    /// When its last version was published (older services: nothing).
    #[serde(default)]
    pub published_at: Option<Timestamp>,
    /// Only for the report to read first (older services: never said).
    #[serde(default)]
    pub report: Option<ReportBrief>,
}

/// What the Board says of the report to read first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ReportBrief {
    /// The conclusion its author wrote.
    pub summary: String,
    /// The human has not opened its last version.
    pub unread: bool,
    /// The files of code written after it.
    pub changes_since: u32,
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
    /// The running step of a recipe or of a lone agent, or the plan item being handled.
    #[serde(default)]
    pub current: Option<String>,
    /// All of them by name; empty when only their number is known.
    #[serde(default)]
    pub steps: Vec<PlanStep>,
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
    pub links: Links,
    /// The ticket its text was imported from.
    pub ticket_url: Option<String>,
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
    #[serde(default)]
    pub requests: Option<honeypot_core::projection::requests::TaskRequests>,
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
    /// The account of each harness its agents worked with.
    #[serde(default)]
    pub accounts: AccountsInUse,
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
    /// Short name its parent gave it, else the one it took.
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
    /// What its events show of its work (older services: nothing).
    #[serde(default)]
    pub pulse: honeypot_core::projection::AgentPulse,
    #[serde(default)]
    pub wait: Option<honeypot_core::projection::AgentWait>,
    /// What other agents expect from it, or expected when it ended.
    #[serde(default)]
    pub requests: honeypot_core::projection::RequestCount,
    /// The files another agent at work changes too, latest first.
    #[serde(default)]
    pub shared_files: Vec<honeypot_core::projection::SharedFile>,
}

impl TaskAgent {
    /// What the screens call it: its label, else words made from its id.
    pub fn title(&self) -> String {
        agent_title(self.label.as_deref(), &self.id)
    }
}

fn agent_title(label: Option<&str>, id: &str) -> String {
    match label.filter(|l| !l.trim().is_empty()) {
        Some(label) => label.to_owned(),
        None => spoken(id),
    }
}

/// An id as words: `code-review-2` is "Code review 2". The first of its kind has no number:
/// `dev-1` is "Dev".
pub fn spoken(id: &str) -> String {
    let words = id.strip_suffix("-1").unwrap_or(id).replace(['-', '_'], " ");
    let mut letters = words.trim().chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => id.to_owned(),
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
    /// The questions nobody answered yet.
    #[serde(default)]
    pub open_questions: usize,
    /// The last version the human read.
    #[serde(default)]
    pub read_version: Option<u32>,
    /// The report to read first, in the list of a task (older services: never said).
    #[serde(default)]
    pub latest_report: bool,
    /// The files of code written after it, when it is the report to read first.
    #[serde(default)]
    pub changes_since: u32,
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
    /// Those asked up to the version shown, with their answer of today.
    #[serde(default)]
    pub questions: Vec<crate::results::AskedQuestion>,
    /// Only when a version was asked for: where the items stand today. The title, the counts
    /// and `items` are then those of the day this version was published.
    #[serde(default)]
    pub tracking: Option<DocumentTracking>,
}

/// The current tracking of a document, next to one of its versions.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DocumentTracking {
    #[serde(default)]
    pub counts: ItemCounts,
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
    fn add_point(
        &self,
        _task: &TaskId,
        _text: &str,
        _review: bool,
        _replaces: Option<u64>,
    ) -> ClientResult<()> {
        Err(ClientError::NotFound("points".into()))
    }
    fn review_points(
        &self,
        _task: &TaskId,
        _request: &RequestId,
        _points: &[u64],
        _comment: &str,
        _words: ReviewWords,
    ) -> ClientResult<()> {
        Err(ClientError::NotFound("points".into()))
    }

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
    /// Replaces the linked projects and groups.
    fn link_task(&self, _task: &TaskId, _links: Links) -> ClientResult<()> {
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

    /// Logical size of the task folder, including its worktrees.
    fn task_bytes(&self, _task: &TaskId) -> ClientResult<u64> {
        unknown()
    }

    fn thread(&self, _task: &TaskId) -> ClientResult<TaskThread> {
        unknown()
    }
    fn request_step(
        &self,
        _task: &TaskId,
        _agent: &AgentRef,
        _seq: u64,
    ) -> ClientResult<Vec<honeypot_core::projection::requests::Evidence>> {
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
    fn notes(&self, _task: &TaskId) -> ClientResult<Vec<TaskNote>> {
        unknown()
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
    fn a_version_of_a_document_reads_with_the_current_tracking() {
        let read = |tracking: &str| -> DocumentDetail {
            let item = |status: &str| {
                format!(
                    r#"{{"id":"F1","title":"Slow","status":"{status}",
                        "updated_at":"2026-12-01T08:00:00Z"}}"#
                )
            };
            let tracking = tracking.replace("ITEM", &item("done"));
            serde_json::from_str(&format!(
                r#"{{"name":"audit","kind":"audit","title":"Audit","version":3,
                    "author":{{"by":"human"}},"updated_by":{{"by":"human"}},
                    "created_at":"2026-12-01T08:00:00Z","updated_at":"2026-12-01T08:00:00Z",
                    "shown_version":1,"text":"","items":[{}]{tracking}}}"#,
                item("todo")
            ))
            .unwrap()
        };
        let old = read(
            r#","tracking":{"counts":{"total":1,"todo":0,"doing":0,"done":1,"verified":0,"dropped":0},"items":[ITEM]}"#,
        );
        assert_eq!(old.items[0].status, ItemStatus::Todo);
        let tracking = old.tracking.unwrap();
        assert_eq!(tracking.items[0].status, ItemStatus::Done);
        assert_eq!(tracking.counts.done, 1);
        assert_eq!(read("").tracking, None);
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
