//! State of a project journal: tasks, their executions and dependencies, chats.
//!
//! The status of an execution lives in **its own** journal (one event = one line in a
//! single file), so the kanban column of a task is computed by combining this state
//! with the execution states: see [`ProjectState::kanban_column`].

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::Projection;
use crate::event::{EventEnvelope, ProjectEvent, QuestionEscalation, TaskParent, WorkMode};
use crate::{
    ChatId, ExecutionId, ExecutionStatus, HarnessKind, KanbanColumn, ProjectId, RequestId, StepId,
    TaskId,
};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectState {
    pub tasks: BTreeMap<TaskId, TaskRecord>,
    pub chats: BTreeMap<ChatId, ChatRecord>,
    /// Priority order of the To-do column, most urgent first (last `TodoReordered`).
    /// Deleted tasks are dropped; see [`ProjectState::todo_rank`].
    #[serde(default)]
    pub todo_order: Vec<TaskId>,
    /// Scheduled launches, by task (§8).
    #[serde(default)]
    pub scheduled: BTreeMap<TaskId, ScheduledLaunch>,
    /// Task proposals from agents that wait for the human, by proposal id.
    #[serde(default)]
    pub proposals: BTreeMap<String, ProposalRecord>,
    /// Stall alerts the human dismissed, by execution (alert ids).
    #[serde(default)]
    pub dismissed_alerts: BTreeMap<ExecutionId, BTreeSet<String>>,
}

/// A task proposed by an agent, not yet accepted or dismissed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposalRecord {
    pub execution: ExecutionId,
    pub step: StepId,
    pub proposed_by: String,
    pub title: String,
    pub description: String,
    pub success_criteria: Vec<String>,
    pub proposed_at: Timestamp,
}

/// A launch planned for later (§8, "lancement programmé").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScheduledLaunch {
    pub at: Timestamp,
    pub orchestration: String,
    pub mode: WorkMode,
    pub repos: Option<Vec<String>>,
    pub scheduled_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskRecord {
    pub title: String,
    pub description: String,
    pub success_criteria: Vec<String>,
    pub ticket_url: Option<String>,
    pub external_content: bool,
    /// Tasks that must be done before this one can start (§8).
    pub depends_on: BTreeSet<TaskId>,
    /// Executions of the task, oldest first.
    pub executions: Vec<ExecutionRef>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// When the human closed the task (§8); `None` while it is open.
    #[serde(default)]
    pub closed_at: Option<Timestamp>,
    /// The task this workstream is part of (§8); `None` for an ordinary task.
    #[serde(default)]
    pub parent: Option<TaskParent>,
    /// A supervisor created this workstream and its launch waits for the human.
    #[serde(default)]
    pub launch_request: Option<LaunchRequest>,
    /// The human refused to launch this workstream (cleared when it is launched anyway).
    #[serde(default)]
    pub launch_refused: Option<LaunchRefusal>,
    /// Latest progress note an agent of the workstream sent to the parent task.
    #[serde(default)]
    pub last_progress: Option<ProgressNote>,
    /// Questions its agents asked the parent supervisor (`ask_parent`), oldest first.
    #[serde(default)]
    pub questions: Vec<RoutedQuestion>,
}

/// A workstream launch waiting for the human's decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaunchRequest {
    pub orchestration: Option<String>,
    /// New instructions of the parent supervisor (a relaunch).
    #[serde(default)]
    pub feedback: Option<String>,
    pub requested_at: Timestamp,
}

/// The human refused a workstream launch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaunchRefusal {
    pub reason: Option<String>,
    pub refused_at: Timestamp,
}

/// A progress note sent by an agent of a workstream (`report_progress`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgressNote {
    pub execution: ExecutionId,
    pub agent: String,
    pub note: String,
    pub at: Timestamp,
}

/// A question an agent of a workstream asked its parent supervisor (`ask_parent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutedQuestion {
    pub request: RequestId,
    pub execution: ExecutionId,
    /// Agent definition name of the asking agent.
    pub agent: String,
    pub question: String,
    pub asked_at: Timestamp,
    /// Set when the question went to the human.
    #[serde(default)]
    pub escalated: Option<QuestionEscalation>,
    #[serde(default)]
    pub escalation_note: Option<String>,
    #[serde(default)]
    pub answer: Option<String>,
    /// Agent name of the supervisor that answered; `None` with an answer = the human.
    #[serde(default)]
    pub answered_by: Option<String>,
    #[serde(default)]
    pub answered_at: Option<Timestamp>,
}

impl RoutedQuestion {
    pub fn is_pending(&self) -> bool {
        self.answered_at.is_none()
    }

    /// Pending and still for the parent supervisor (not handed to the human).
    pub fn is_for_supervisor(&self) -> bool {
        self.is_pending() && self.escalated.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionRef {
    pub execution: ExecutionId,
    pub orchestration: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRecord {
    pub harness: HarnessKind,
    pub model: Option<String>,
    pub created_at: Timestamp,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

impl TaskRecord {
    /// The most recent execution, which drives the kanban column.
    pub fn latest_execution(&self) -> Option<&ExecutionId> {
        self.executions.last().map(|e| &e.execution)
    }

    /// A closed task (§8) is out of the kanban and of the default lists.
    pub fn is_closed(&self) -> bool {
        self.closed_at.is_some()
    }

    /// A workstream is a child of another task (§8).
    pub fn is_workstream(&self) -> bool {
        self.parent.is_some()
    }
}

impl ProjectState {
    /// The human dismissed the stall alert `alert` of `execution`.
    pub fn alert_dismissed(&self, execution: &ExecutionId, alert: &str) -> bool {
        self.dismissed_alerts
            .get(execution)
            .is_some_and(|ids| ids.contains(alert))
    }

    /// Kanban column of `task` (`None` if the task does not exist).
    ///
    /// `status_of` gives the current status of an execution (from its
    /// `ExecutionState::status`); an execution without a known state counts as queued.
    pub fn kanban_column(
        &self,
        task: &TaskId,
        status_of: impl Fn(&ExecutionId) -> Option<ExecutionStatus>,
    ) -> Option<KanbanColumn> {
        let record = self.tasks.get(task)?;
        let status = record
            .latest_execution()
            .map(|e| status_of(e).unwrap_or(ExecutionStatus::Queued));
        Some(KanbanColumn::from_execution(status))
    }

    /// Rank of `task` in the To-do column: its place in [`ProjectState::todo_order`],
    /// or `None` when the human never placed it (it then follows, by creation date).
    pub fn todo_rank(&self, task: &TaskId) -> Option<usize> {
        self.todo_order.iter().position(|t| t == task)
    }

    fn question_mut(&mut self, task: &TaskId, request: &RequestId) -> Option<&mut RoutedQuestion> {
        self.tasks
            .get_mut(task)?
            .questions
            .iter_mut()
            .find(|q| &q.request == request)
    }

    /// The routed question `request` of any task.
    pub fn question(&self, request: &RequestId) -> Option<(&TaskId, &RoutedQuestion)> {
        self.tasks.iter().find_map(|(id, r)| {
            r.questions
                .iter()
                .find(|q| &q.request == request)
                .map(|q| (id, q))
        })
    }

    /// The workstreams of this project whose parent is `parent_task` of `parent_project`,
    /// oldest first.
    pub fn workstreams_of(
        &self,
        parent_project: &ProjectId,
        parent_task: &TaskId,
    ) -> Vec<(&TaskId, &TaskRecord)> {
        let mut out: Vec<(&TaskId, &TaskRecord)> = self
            .tasks
            .iter()
            .filter(|(_, r)| {
                r.parent
                    .as_ref()
                    .is_some_and(|p| &p.project == parent_project && &p.task == parent_task)
            })
            .collect();
        out.sort_by_key(|(_, r)| r.created_at);
        out
    }

    /// A task is blocked while one of its dependencies is not done (§8:
    /// "stays in To do with a blocked badge").
    pub fn is_blocked(
        &self,
        task: &TaskId,
        status_of: impl Fn(&ExecutionId) -> Option<ExecutionStatus>,
    ) -> bool {
        let Some(record) = self.tasks.get(task) else {
            return false;
        };
        record.depends_on.iter().any(|dep| {
            self.kanban_column(dep, &status_of)
                .is_some_and(|c| c != KanbanColumn::Done)
        })
    }
}

impl Projection for ProjectState {
    type Event = ProjectEvent;
    /// Version 4: workstreams (parent link, launch approval, progress notes).
    const STATE_VERSION: u32 = 4;

    fn apply(&mut self, envelope: &EventEnvelope<ProjectEvent>) {
        let ts = envelope.ts;
        match &envelope.event {
            ProjectEvent::TaskCreated {
                task,
                title,
                description,
                success_criteria,
                ticket_url,
                external_content,
                parent,
            } => {
                self.tasks.insert(
                    task.clone(),
                    TaskRecord {
                        title: title.clone(),
                        description: description.clone(),
                        success_criteria: success_criteria.clone(),
                        ticket_url: ticket_url.clone(),
                        external_content: *external_content,
                        depends_on: BTreeSet::new(),
                        executions: Vec::new(),
                        created_at: ts,
                        updated_at: ts,
                        closed_at: None,
                        parent: parent.clone(),
                        launch_request: None,
                        launch_refused: None,
                        last_progress: None,
                        questions: Vec::new(),
                    },
                );
            }
            ProjectEvent::TaskUpdated {
                task,
                title,
                description,
                success_criteria,
            } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    if let Some(title) = title {
                        record.title.clone_from(title);
                    }
                    if let Some(description) = description {
                        record.description.clone_from(description);
                    }
                    if let Some(criteria) = success_criteria {
                        record.success_criteria.clone_from(criteria);
                    }
                    record.updated_at = ts;
                }
            }
            ProjectEvent::ExecutionCreated {
                task,
                execution,
                orchestration,
            } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    record.executions.push(ExecutionRef {
                        execution: execution.clone(),
                        orchestration: orchestration.clone(),
                        created_at: ts,
                    });
                    // Launched: no decision is pending any more, a refusal no longer holds.
                    record.launch_request = None;
                    record.launch_refused = None;
                    record.updated_at = ts;
                }
            }
            ProjectEvent::ChatCreated {
                chat,
                harness,
                model,
                agent,
                title,
            } => {
                self.chats.insert(
                    chat.clone(),
                    ChatRecord {
                        harness: *harness,
                        model: model.clone(),
                        created_at: ts,
                        agent: agent.clone(),
                        title: title.clone(),
                    },
                );
            }
            ProjectEvent::TaskDeleted { task } => {
                self.tasks.remove(task);
                self.todo_order.retain(|t| t != task);
                self.scheduled.remove(task);
                for record in self.tasks.values_mut() {
                    record.depends_on.remove(task);
                }
            }
            ProjectEvent::TaskDependencyAdded { task, depends_on } => {
                if task != depends_on
                    && self.tasks.contains_key(depends_on)
                    && let Some(record) = self.tasks.get_mut(task)
                {
                    record.depends_on.insert(depends_on.clone());
                    record.updated_at = ts;
                }
            }
            ProjectEvent::TaskDependencyRemoved { task, depends_on } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    record.depends_on.remove(depends_on);
                    record.updated_at = ts;
                }
            }
            ProjectEvent::TodoReordered { order } => {
                let mut seen = BTreeSet::new();
                self.todo_order = order
                    .iter()
                    .filter(|t| self.tasks.contains_key(*t) && seen.insert((*t).clone()))
                    .cloned()
                    .collect();
            }
            ProjectEvent::LaunchScheduled {
                task,
                at,
                orchestration,
                mode,
                repos,
            } => {
                if self.tasks.contains_key(task) {
                    self.scheduled.insert(
                        task.clone(),
                        ScheduledLaunch {
                            at: *at,
                            orchestration: orchestration.clone(),
                            mode: *mode,
                            repos: repos.clone(),
                            scheduled_at: ts,
                        },
                    );
                }
            }
            ProjectEvent::LaunchUnscheduled { task, .. } => {
                self.scheduled.remove(task);
            }
            ProjectEvent::TaskProposed {
                proposal,
                execution,
                title,
                description,
                success_criteria,
                proposed_by,
                step,
            } => {
                self.proposals.insert(
                    proposal.clone(),
                    ProposalRecord {
                        execution: execution.clone(),
                        step: step.clone(),
                        proposed_by: proposed_by.clone(),
                        title: title.clone(),
                        description: description.clone(),
                        success_criteria: success_criteria.clone(),
                        proposed_at: ts,
                    },
                );
            }
            ProjectEvent::TaskProposalResolved { proposal, .. } => {
                self.proposals.remove(proposal);
            }
            ProjectEvent::TaskClosed { task } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    record.closed_at = Some(ts);
                    record.updated_at = ts;
                }
                self.todo_order.retain(|t| t != task);
                self.scheduled.remove(task);
            }
            ProjectEvent::TaskReopened { task } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    record.closed_at = None;
                    record.updated_at = ts;
                }
            }
            ProjectEvent::WorkstreamLaunchRequested {
                task,
                orchestration,
                feedback,
            } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    record.launch_request = Some(LaunchRequest {
                        orchestration: orchestration.clone(),
                        feedback: feedback.clone(),
                        requested_at: ts,
                    });
                    record.launch_refused = None;
                    record.updated_at = ts;
                }
            }
            ProjectEvent::WorkstreamLaunchResolved {
                task,
                execution,
                reason,
            } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    record.launch_request = None;
                    if execution.is_none() {
                        record.launch_refused = Some(LaunchRefusal {
                            reason: reason.clone(),
                            refused_at: ts,
                        });
                    }
                    record.updated_at = ts;
                }
            }
            ProjectEvent::WorkstreamProgressReported {
                task,
                execution,
                agent,
                note,
            } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    record.last_progress = Some(ProgressNote {
                        execution: execution.clone(),
                        agent: agent.clone(),
                        note: note.clone(),
                        at: ts,
                    });
                    record.updated_at = ts;
                }
            }
            // A message is delivered to the running agents; it changes no task state.
            ProjectEvent::WorkstreamMessageSent { .. } => {}
            ProjectEvent::StallAlertDismissed { execution, alert } => {
                self.dismissed_alerts
                    .entry(execution.clone())
                    .or_default()
                    .insert(alert.clone());
            }
            ProjectEvent::WorkstreamQuestionAsked {
                task,
                execution,
                request,
                agent,
                question,
            } => {
                if let Some(record) = self.tasks.get_mut(task) {
                    record.questions.push(RoutedQuestion {
                        request: request.clone(),
                        execution: execution.clone(),
                        agent: agent.clone(),
                        question: question.clone(),
                        asked_at: ts,
                        escalated: None,
                        escalation_note: None,
                        answer: None,
                        answered_by: None,
                        answered_at: None,
                    });
                    record.updated_at = ts;
                }
            }
            ProjectEvent::WorkstreamQuestionEscalated {
                task,
                request,
                reason,
                note,
            } => {
                if let Some(q) = self.question_mut(task, request)
                    && q.is_pending()
                    && q.escalated.is_none()
                {
                    q.escalated = Some(*reason);
                    q.escalation_note = note.clone();
                }
            }
            ProjectEvent::WorkstreamQuestionAnswered {
                task,
                request,
                by,
                answer,
            } => {
                if let Some(q) = self.question_mut(task, request) {
                    // First answer wins.
                    if q.is_pending() {
                        q.answer = Some(answer.clone());
                        q.answered_by = by.clone();
                        q.answered_at = Some(ts);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::test_util::envelopes;

    fn created(id: &str) -> ProjectEvent {
        ProjectEvent::TaskCreated {
            task: id.into(),
            title: format!("Task {id}"),
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
            parent: None,
        }
    }

    #[test]
    fn workstreams_follow_their_launch_and_progress() {
        let child = |id: &str, parent_task: &str| ProjectEvent::TaskCreated {
            task: id.into(),
            title: format!("Task {id}"),
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
            parent: Some(TaskParent::manual("api".into(), parent_task.into())),
        };
        let events = envelopes(vec![
            created("plain"),
            child("w1", "mother"),
            child("w2", "mother"),
            child("w3", "other"),
            ProjectEvent::WorkstreamLaunchRequested {
                task: "w1".into(),
                orchestration: Some("dev".into()),
                feedback: None,
            },
            ProjectEvent::WorkstreamLaunchRequested {
                task: "w2".into(),
                orchestration: None,
                feedback: None,
            },
            ProjectEvent::WorkstreamLaunchResolved {
                task: "w2".into(),
                execution: None,
                reason: Some("later".into()),
            },
            ProjectEvent::WorkstreamProgressReported {
                task: "w1".into(),
                execution: "e9".into(),
                agent: "dev".into(),
                note: "schema done".into(),
            },
        ]);
        let state = ProjectState::replay(&events);
        assert!(!state.tasks[&TaskId::from("plain")].is_workstream());
        let ws = state.workstreams_of(&"api".into(), &"mother".into());
        let ids: Vec<&str> = ws.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["w1", "w2"]);
        let w1 = &state.tasks[&TaskId::from("w1")];
        assert_eq!(
            w1.launch_request.as_ref().unwrap().orchestration.as_deref(),
            Some("dev")
        );
        assert_eq!(w1.last_progress.as_ref().unwrap().note, "schema done");
        let w2 = &state.tasks[&TaskId::from("w2")];
        assert!(w2.launch_request.is_none());
        // A relaunch request is a new decision.
        let mut more = events.clone();
        more.extend(envelopes(vec![
            ProjectEvent::WorkstreamQuestionAsked {
                task: "w1".into(),
                execution: "e9".into(),
                request: "q1".into(),
                agent: "dev".into(),
                question: "Which route?".into(),
            },
            ProjectEvent::WorkstreamQuestionEscalated {
                task: "w1".into(),
                request: "q1".into(),
                reason: QuestionEscalation::Timeout,
                note: None,
            },
            ProjectEvent::WorkstreamQuestionAnswered {
                task: "w1".into(),
                request: "q1".into(),
                by: None,
                answer: "/v2".into(),
            },
            // Too late: the human answered first.
            ProjectEvent::WorkstreamQuestionAnswered {
                task: "w1".into(),
                request: "q1".into(),
                by: Some("lead".into()),
                answer: "/v1".into(),
            },
        ]));
        let state = ProjectState::replay(&more);
        let (task, q) = state.question(&"q1".into()).unwrap();
        assert_eq!(task.as_str(), "w1");
        assert_eq!(q.escalated, Some(QuestionEscalation::Timeout));
        assert_eq!(q.answer.as_deref(), Some("/v2"));
        assert_eq!(q.answered_by, None);
        assert!(!q.is_pending());
        assert_eq!(
            w2.launch_refused.as_ref().unwrap().reason.as_deref(),
            Some("later")
        );
    }

    #[test]
    fn proposals_wait_until_resolved() {
        let proposed = |id: &str| ProjectEvent::TaskProposed {
            proposal: id.into(),
            execution: "e1".into(),
            title: format!("Proposal {id}"),
            description: String::new(),
            success_criteria: vec![],
            proposed_by: "reviewer".into(),
            step: "review".into(),
        };
        let events = envelopes(vec![
            proposed("p1"),
            proposed("p2"),
            ProjectEvent::TaskProposalResolved {
                proposal: "p1".into(),
                accepted_as: Some("t1".into()),
            },
        ]);
        let state = ProjectState::replay(&events);
        assert_eq!(state.proposals.keys().collect::<Vec<_>>(), vec!["p2"]);
        assert_eq!(state.proposals["p2"].proposed_by, "reviewer");
    }

    #[test]
    fn tasks_executions_and_dependencies() {
        let events = envelopes(vec![
            created("a"),
            created("b"),
            ProjectEvent::TaskDependencyAdded {
                task: "b".into(),
                depends_on: "a".into(),
            },
            ProjectEvent::ExecutionCreated {
                task: "a".into(),
                execution: "e1".into(),
                orchestration: "default".into(),
            },
            ProjectEvent::ExecutionCreated {
                task: "a".into(),
                execution: "e2".into(),
                orchestration: "default".into(),
            },
            ProjectEvent::TaskUpdated {
                task: "a".into(),
                title: Some("Renamed".into()),
                description: None,
                success_criteria: None,
            },
        ]);
        let state = ProjectState::replay(&events);
        let a = TaskId::from("a");
        let b = TaskId::from("b");
        assert_eq!(state.tasks[&a].title, "Renamed");
        assert_eq!(
            state.tasks[&a].latest_execution(),
            Some(&ExecutionId::from("e2"))
        );

        // Latest execution drives the column; the older one is ignored.
        let status = |e: &ExecutionId| match e.as_str() {
            "e1" => Some(ExecutionStatus::Failed),
            _ => Some(ExecutionStatus::WaitingReview),
        };
        assert_eq!(
            state.kanban_column(&a, status),
            Some(KanbanColumn::ToReview)
        );
        assert_eq!(state.kanban_column(&b, status), Some(KanbanColumn::Todo));
        assert!(state.is_blocked(&b, status));
        assert!(!state.is_blocked(&b, |_| Some(ExecutionStatus::Succeeded)));
        // Unknown execution state: counted as in progress.
        assert_eq!(
            state.kanban_column(&a, |_| None),
            Some(KanbanColumn::InProgress)
        );
    }

    #[test]
    fn deleting_a_task_drops_dependencies_on_it() {
        let events = envelopes(vec![
            created("a"),
            created("b"),
            ProjectEvent::TaskDependencyAdded {
                task: "b".into(),
                depends_on: "a".into(),
            },
            ProjectEvent::TaskDeleted { task: "a".into() },
        ]);
        let state = ProjectState::replay(&events);
        assert!(state.tasks[&TaskId::from("b")].depends_on.is_empty());
    }

    #[test]
    fn todo_order_keeps_known_tasks_once() {
        let events = envelopes(vec![
            created("a"),
            created("b"),
            created("c"),
            ProjectEvent::TodoReordered {
                order: vec!["c".into(), "ghost".into(), "a".into(), "c".into()],
            },
            ProjectEvent::TaskDeleted { task: "a".into() },
        ]);
        let state = ProjectState::replay(&events);
        assert_eq!(state.todo_order, vec![TaskId::from("c")]);
        assert_eq!(state.todo_rank(&"c".into()), Some(0));
        assert_eq!(state.todo_rank(&"b".into()), None);
    }

    #[test]
    fn closing_and_reopening_a_task() {
        let state = ProjectState::replay(&envelopes(vec![
            created("a"),
            ProjectEvent::TodoReordered {
                order: vec!["a".into()],
            },
            ProjectEvent::TaskClosed { task: "a".into() },
            ProjectEvent::TaskClosed {
                task: "ghost".into(),
            },
        ]));
        let a = TaskId::from("a");
        assert!(state.tasks[&a].is_closed());
        assert!(state.todo_order.is_empty());
        let mut events = envelopes(vec![
            created("a"),
            ProjectEvent::TaskClosed { task: "a".into() },
            ProjectEvent::TaskReopened { task: "a".into() },
        ]);
        let reopened = ProjectState::replay(&events);
        assert!(!reopened.tasks[&a].is_closed());
        events.truncate(2);
        assert!(ProjectState::replay(&events).tasks[&a].is_closed());
    }

    #[test]
    fn scheduled_launches_come_and_go() {
        let at: Timestamp = "2030-01-01T08:00:00Z".parse().unwrap();
        let schedule = |task: &str| ProjectEvent::LaunchScheduled {
            task: task.into(),
            at,
            orchestration: "default".into(),
            mode: WorkMode::Worktree,
            repos: None,
        };
        let state = ProjectState::replay(&envelopes(vec![
            created("a"),
            created("b"),
            schedule("a"),
            schedule("b"),
            schedule("ghost"),
            ProjectEvent::LaunchUnscheduled {
                task: "b".into(),
                reason: None,
            },
        ]));
        assert_eq!(state.scheduled.len(), 1);
        assert_eq!(state.scheduled[&TaskId::from("a")].at, at);
    }
}
