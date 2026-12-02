//! Workstreams (§8 "Chantiers dans d'autres projets"): child tasks of a parent task, possibly in
//! other projects. The DTOs the screens read, and the calls that act on them.
//!
//! The workstreams of a parent come with its [`TaskCard`] (the kanban reads them); the routed
//! questions of its agents are read on their own (the parent's activity tab). [`WorkstreamClient`]
//! is a supertrait of [`ServiceClient`]; the HTTP and cached implementations live here, the demo
//! one in `mock.rs`.

use honeypot_core::{
    ExecutionId, ExecutionStatus, ProjectId, QuestionEscalation, RequestId, StateFamily, TaskId,
    WorkstreamEnd, WorkstreamStart,
};
use jiff::Timestamp;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::cache::{CachedClient, Key, Value as CacheValue};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, LaunchOptions, WorkMode, project_label};

// ---------------------------------------------------------------- DTOs

/// The parent task of a workstream, as a task or a decision shows it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ParentRef {
    pub project: ProjectId,
    pub task: TaskId,
    /// `false` when the parent task (or its project) is gone: the child shows on its own.
    #[serde(default)]
    pub found: bool,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub project_name: Option<String>,
}

impl ParentRef {
    /// The parent's title, else its id.
    pub fn label(&self) -> String {
        self.title
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| self.task.to_string())
    }

    pub fn project_label(&self) -> String {
        project_label(&self.project, self.project_name.as_deref().unwrap_or(""))
    }
}

/// The last `report_progress` note of a workstream's agents.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ProgressNote {
    pub agent: String,
    pub note: String,
    pub at: Timestamp,
}

/// A question of a workstream agent still open (with the parent supervisor or the human).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OpenQuestion {
    pub id: RequestId,
    pub agent: String,
    pub question: String,
    pub asked_at: Timestamp,
    #[serde(default)]
    pub escalated: bool,
}

/// One workstream of a parent task (`GET .../workstreams`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Workstream {
    pub project: ProjectId,
    /// Human name of its project; filled from the kanban (the service summary has none).
    #[serde(default)]
    pub project_name: String,
    pub task: TaskId,
    #[serde(default)]
    pub key: Option<String>,
    pub title: String,
    #[serde(default)]
    pub start: WorkstreamStart,
    /// `false` when its task or project is gone.
    #[serde(default = "yes")]
    pub available: bool,
    pub family: StateFamily,
    #[serde(default)]
    pub status: Option<ExecutionStatus>,
    #[serde(default)]
    pub execution: Option<ExecutionId>,
    #[serde(default)]
    pub end: Option<WorkstreamEnd>,
    #[serde(default)]
    pub closed: bool,
    #[serde(default)]
    pub launch_pending: bool,
    #[serde(default)]
    pub steps_done: usize,
    #[serde(default)]
    pub steps_total: usize,
    #[serde(default)]
    pub current_step: Option<String>,
    #[serde(default)]
    pub last_activity: Option<Timestamp>,
    #[serde(default)]
    pub pending_decisions: usize,
    #[serde(default)]
    pub pull_requests: Vec<String>,
    #[serde(default)]
    pub summary_path: Option<String>,
    #[serde(default)]
    pub outputs: Vec<String>,
    #[serde(default)]
    pub last_progress: Option<ProgressNote>,
    #[serde(default)]
    pub questions: Vec<OpenQuestion>,
}

fn yes() -> bool {
    true
}

impl Workstream {
    pub fn project_label(&self) -> String {
        project_label(&self.project, &self.project_name)
    }
}

/// The workstreams of a parent task, with the state they add up to (service `brief.family`).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskWorkstreams {
    pub family: StateFamily,
    pub items: Vec<Workstream>,
}

/// A question of a workstream agent routed to the parent (`GET .../workstream-questions`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RoutedQuestion {
    pub project: ProjectId,
    pub task: TaskId,
    #[serde(default)]
    pub task_title: String,
    pub execution: ExecutionId,
    pub request: RequestId,
    pub agent: String,
    pub question: String,
    pub asked_at: Timestamp,
    /// Why it went to the human; `None` while the supervisor holds it (or answered it).
    #[serde(default)]
    pub escalated: Option<QuestionEscalation>,
    #[serde(default)]
    pub escalation_note: Option<String>,
    #[serde(default)]
    pub answer: Option<String>,
    /// The supervisor agent that answered; `None` with an answer = the human.
    #[serde(default)]
    pub answered_by: Option<String>,
    #[serde(default)]
    pub answered_at: Option<Timestamp>,
}

/// Why an `ask_parent` question reached the human, with the supervisor's note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Escalation {
    pub why: QuestionEscalation,
    pub note: Option<String>,
}

/// The workstream side of a decision: shown under its parent task, with its origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionLink {
    pub parent: ParentRef,
    /// The agent that asked, when known ("agent dev").
    pub agent: Option<String>,
    /// Set on the `ask_parent` questions that reached the human.
    pub escalation: Option<Escalation>,
}

/// "Ajouter un chantier": what the dialog sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWorkstream {
    pub project: ProjectId,
    pub title: String,
    pub description: String,
    pub criteria: Vec<String>,
}

// ---------------------------------------------------------------- the trait

/// The workstream calls. Defaults answer "not found" (clients that do not know workstreams).
pub trait WorkstreamClient {
    /// Every question routed by the workstream agents of `task`, oldest first.
    fn workstream_questions(
        &self,
        project: &ProjectId,
        task: &TaskId,
    ) -> ClientResult<Vec<RoutedQuestion>> {
        let _ = (project, task);
        Err(ClientError::NotFound("workstreams".into()))
    }
    /// The human adds a workstream to the parent task.
    fn add_workstream(
        &self,
        project: &ProjectId,
        task: &TaskId,
        workstream: NewWorkstream,
    ) -> ClientResult<()> {
        let _ = (project, task, workstream);
        Err(ClientError::NotFound("workstreams".into()))
    }
    /// A message to the running workstream `task` (e.g. to correct a supervisor's answer).
    fn workstream_message(
        &self,
        project: &ProjectId,
        task: &TaskId,
        text: &str,
    ) -> ClientResult<()> {
        let _ = (project, task, text);
        Err(ClientError::NotFound("workstreams".into()))
    }
    /// Launches a workstream whose launch waits for the human.
    fn approve_launch(
        &self,
        project: &ProjectId,
        task: &TaskId,
        options: LaunchOptions,
    ) -> ClientResult<()> {
        let _ = (project, task, options);
        Err(ClientError::NotFound("workstreams".into()))
    }
    /// Refuses that launch; the reason goes to the parent supervisor.
    fn refuse_launch(
        &self,
        project: &ProjectId,
        task: &TaskId,
        reason: Option<String>,
    ) -> ClientResult<()> {
        let _ = (project, task, reason);
        Err(ClientError::NotFound("workstreams".into()))
    }
    /// Cancels the execution, and its running workstreams when asked.
    fn cancel_with_workstreams(
        &self,
        execution: &ExecutionId,
        workstreams: bool,
    ) -> ClientResult<()> {
        let _ = (execution, workstreams);
        Err(ClientError::NotFound("workstreams".into()))
    }
    /// Goes back before a step; the warnings of the service (`workstreams_not_cancelled`).
    fn rewind_warned(
        &self,
        execution: &ExecutionId,
        step: &str,
        force: bool,
    ) -> ClientResult<Vec<String>> {
        let _ = (execution, step, force);
        Err(ClientError::NotFound("workstreams".into()))
    }
}

// ---------------------------------------------------------------- HTTP

/// `GET .../workstreams`.
#[derive(Debug, Clone, Deserialize)]
pub struct ApiWorkstreams {
    #[serde(default)]
    pub workstreams: Vec<Workstream>,
}

/// `brief` of a parent's task view.
#[derive(Debug, Clone, Deserialize)]
pub struct ApiBrief {
    pub family: StateFamily,
}

fn task_path(project: &ProjectId, task: &TaskId) -> String {
    format!(
        "/projects/{}/tasks/{}",
        segment(project.as_str()),
        segment(task.as_str())
    )
}

/// The body of a launch approval: only what the human changed is sent.
pub fn approve_body(options: &LaunchOptions) -> Value {
    let mut body = serde_json::Map::new();
    if !options.orchestration.is_empty() {
        body.insert("orchestration".into(), json!(options.orchestration));
    }
    body.insert(
        "mode".into(),
        json!(match options.mode {
            WorkMode::Worktree => "worktree",
            WorkMode::CurrentBranch => "current_branch",
        }),
    );
    if !options.repos.is_empty() {
        body.insert("repos".into(), json!(options.repos));
    }
    Value::Object(body)
}

/// The `warnings` of an execution view (the answer of a rewind).
pub fn warnings_of(text: &str) -> Vec<String> {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|v| v.get("warnings").cloned())
        .and_then(|w| serde_json::from_value(w).ok())
        .unwrap_or_default()
}

impl HttpClient {
    /// The workstreams of a parent task.
    pub(super) fn workstreams_of(
        &self,
        project: &ProjectId,
        task: &TaskId,
    ) -> ClientResult<Vec<Workstream>> {
        let list: ApiWorkstreams =
            self.get(&format!("{}/workstreams", task_path(project, task)))?;
        Ok(list.workstreams)
    }
}

impl WorkstreamClient for HttpClient {
    fn workstream_questions(
        &self,
        project: &ProjectId,
        task: &TaskId,
    ) -> ClientResult<Vec<RoutedQuestion>> {
        self.get(&format!(
            "{}/workstream-questions",
            task_path(project, task)
        ))
    }

    fn add_workstream(
        &self,
        project: &ProjectId,
        task: &TaskId,
        workstream: NewWorkstream,
    ) -> ClientResult<()> {
        let body = json!({
            "project": workstream.project.as_str(),
            "title": workstream.title,
            "description": workstream.description,
            "success_criteria": workstream.criteria,
        });
        self.send(
            Method::POST,
            &format!("{}/workstreams", task_path(project, task)),
            Some(&body),
        )?;
        Ok(())
    }

    fn workstream_message(
        &self,
        project: &ProjectId,
        task: &TaskId,
        text: &str,
    ) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("{}/workstream-message", task_path(project, task)),
            Some(&json!({ "text": text })),
        )?;
        Ok(())
    }

    fn approve_launch(
        &self,
        project: &ProjectId,
        task: &TaskId,
        options: LaunchOptions,
    ) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("{}/launch/approve", task_path(project, task)),
            Some(&approve_body(&options)),
        )?;
        Ok(())
    }

    fn refuse_launch(
        &self,
        project: &ProjectId,
        task: &TaskId,
        reason: Option<String>,
    ) -> ClientResult<()> {
        let body = match reason.filter(|r| !r.trim().is_empty()) {
            Some(reason) => json!({ "reason": reason }),
            None => json!({}),
        };
        self.send(
            Method::POST,
            &format!("{}/launch/refuse", task_path(project, task)),
            Some(&body),
        )?;
        Ok(())
    }

    fn cancel_with_workstreams(
        &self,
        execution: &ExecutionId,
        workstreams: bool,
    ) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("/executions/{}/cancel", segment(execution.as_str())),
            Some(&json!({ "cancel_workstreams": workstreams })),
        )?;
        self.forget(execution);
        Ok(())
    }

    fn rewind_warned(
        &self,
        execution: &ExecutionId,
        step: &str,
        force: bool,
    ) -> ClientResult<Vec<String>> {
        let text = self.send(
            Method::POST,
            &format!("/executions/{}/rewind", segment(execution.as_str())),
            Some(&json!({ "step": step, "force": force })),
        )?;
        self.forget(execution);
        Ok(warnings_of(&text))
    }
}

// ---------------------------------------------------------------- cache

impl WorkstreamClient for CachedClient {
    fn workstream_questions(
        &self,
        project: &ProjectId,
        task: &TaskId,
    ) -> ClientResult<Vec<RoutedQuestion>> {
        self.read(
            Key::WorkstreamQuestions(project.clone(), task.clone()),
            |v| match v {
                CacheValue::Questions(x) => Some(x.clone()),
                _ => None,
            },
        )
    }

    fn add_workstream(
        &self,
        project: &ProjectId,
        task: &TaskId,
        workstream: NewWorkstream,
    ) -> ClientResult<()> {
        self.wrote(self.inner().add_workstream(project, task, workstream))
    }

    fn workstream_message(
        &self,
        project: &ProjectId,
        task: &TaskId,
        text: &str,
    ) -> ClientResult<()> {
        self.wrote(self.inner().workstream_message(project, task, text))
    }

    fn approve_launch(
        &self,
        project: &ProjectId,
        task: &TaskId,
        options: LaunchOptions,
    ) -> ClientResult<()> {
        self.wrote(self.inner().approve_launch(project, task, options))
    }

    fn refuse_launch(
        &self,
        project: &ProjectId,
        task: &TaskId,
        reason: Option<String>,
    ) -> ClientResult<()> {
        self.wrote(self.inner().refuse_launch(project, task, reason))
    }

    fn cancel_with_workstreams(
        &self,
        execution: &ExecutionId,
        workstreams: bool,
    ) -> ClientResult<()> {
        self.wrote(self.inner().cancel_with_workstreams(execution, workstreams))
    }

    fn rewind_warned(
        &self,
        execution: &ExecutionId,
        step: &str,
        force: bool,
    ) -> ClientResult<Vec<String>> {
        self.wrote(self.inner().rewind_warned(execution, step, force))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_workstream_summary_reads_with_its_defaults() {
        let ws: Workstream = serde_json::from_value(json!({
            "project": "site-web", "task": "t1", "title": "Page", "start": "now",
            "available": true, "family": "your_turn", "status": "waiting_answer",
            "closed": false, "launch_pending": false, "steps_done": 2, "steps_total": 6,
            "pending_decisions": 1, "pull_requests": ["https://x/pr/1"], "outputs": [],
            "last_progress": {"agent": "dev", "note": "half way", "at": "2026-12-01T10:00:00Z"},
            "questions": [{"id": "r1", "agent": "dev", "question": "Q?",
                           "asked_at": "2026-12-01T10:00:00Z", "escalated": true}]
        }))
        .unwrap();
        assert_eq!(ws.family, StateFamily::YourTurn);
        assert_eq!(ws.steps_total, 6);
        assert_eq!(ws.last_progress.unwrap().note, "half way");
        assert!(ws.questions[0].escalated);
        let bare: Workstream = serde_json::from_value(json!({
            "project": "p", "task": "t", "title": "T", "family": "waiting"
        }))
        .unwrap();
        assert!(bare.available);
        assert!(bare.end.is_none());
    }

    #[test]
    fn a_routed_question_reads_its_escalation() {
        let q: Vec<RoutedQuestion> = serde_json::from_value(json!([{
            "project": "site-web", "task": "t1", "task_title": "Page", "execution": "e1",
            "request": "r1", "agent": "dev", "question": "Q?", "asked_at": "2026-12-01T10:00:00Z",
            "escalated": "timeout", "escalation_note": null, "answer": null,
            "answered_by": null, "answered_at": null
        }]))
        .unwrap();
        assert_eq!(q[0].escalated, Some(QuestionEscalation::Timeout));
    }

    #[test]
    fn approval_sends_only_what_is_set_and_rewind_reads_its_warnings() {
        let body = approve_body(&LaunchOptions {
            orchestration: "bugfix".into(),
            mode: WorkMode::CurrentBranch,
            repos: vec![],
        });
        assert_eq!(
            body,
            json!({"orchestration": "bugfix", "mode": "current_branch"})
        );
        assert_eq!(
            warnings_of(r#"{"id":"e","warnings":["workstreams_not_cancelled"]}"#),
            vec!["workstreams_not_cancelled".to_string()]
        );
        assert!(warnings_of(r#"{"id":"e"}"#).is_empty());
    }
}
