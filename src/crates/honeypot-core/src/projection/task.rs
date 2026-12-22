//! State of a task journal: the task, its executions, its planning, its proposals.
//!
//! The status of an execution lives in **its own** journal (one event = one line in a
//! single file), so the kanban column of a task is computed by combining this state
//! with the execution states: see [`super::TaskBoard::kanban_column`].

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::Projection;
use crate::event::{EventEnvelope, QuestionEscalation, TaskEvent, TaskParent, WorkMode};
use crate::{ExecutionId, ProjectId, RequestId, StepId, TaskId};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskState {
    /// `None` until `TaskCreated` (a journal cut right after its creation).
    pub task: Option<TaskId>,
    pub record: Option<TaskRecord>,
    /// Scheduled launch (§8).
    pub scheduled: Option<ScheduledLaunch>,
    /// Task proposals from its agents that wait for the human, by proposal id.
    pub proposals: BTreeMap<String, ProposalRecord>,
    /// Stall alerts the human dismissed, by execution (alert ids).
    pub dismissed_alerts: BTreeMap<ExecutionId, BTreeSet<String>>,
    /// The human confirmed the deletion; it must be carried to its end.
    pub deleting: bool,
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
    /// Linked projects, the main one first. They are the scope of the task: the folders
    /// and repositories its agents can use. Empty for a task without a project.
    pub projects: Vec<ProjectId>,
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
    /// The project whose configuration it runs with.
    pub project: ProjectId,
    pub orchestration: String,
    pub created_at: Timestamp,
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

    /// The main project: the first linked one.
    pub fn main_project(&self) -> Option<&ProjectId> {
        self.projects.first()
    }

    /// A workstream is a child of another task (§8).
    pub fn is_workstream(&self) -> bool {
        self.parent.is_some()
    }
}

/// `projects` without repetitions, in order.
fn unique(projects: &[ProjectId]) -> Vec<ProjectId> {
    let mut seen = BTreeSet::new();
    projects
        .iter()
        .filter(|p| seen.insert((*p).clone()))
        .cloned()
        .collect()
}

impl TaskState {
    fn question_mut(&mut self, request: &RequestId) -> Option<&mut RoutedQuestion> {
        self.record
            .as_mut()?
            .questions
            .iter_mut()
            .find(|q| &q.request == request)
    }
}

impl Projection for TaskState {
    type Event = TaskEvent;
    const STATE_VERSION: u32 = 1;

    fn apply(&mut self, envelope: &EventEnvelope<TaskEvent>) {
        let ts = envelope.ts;
        match &envelope.event {
            TaskEvent::TaskCreated {
                task,
                title,
                projects,
                description,
                success_criteria,
                ticket_url,
                external_content,
                parent,
            } => {
                self.task = Some(task.clone());
                self.record = Some(TaskRecord {
                    title: title.clone(),
                    projects: unique(projects),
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
                });
            }
            TaskEvent::TaskUpdated {
                title,
                description,
                success_criteria,
            } => {
                if let Some(record) = self.record.as_mut() {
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
            TaskEvent::ProjectsLinked { projects } => {
                if let Some(record) = self.record.as_mut() {
                    record.projects = unique(projects);
                    record.updated_at = ts;
                }
            }
            TaskEvent::TaskDeleting => self.deleting = true,
            TaskEvent::ExecutionCreated {
                execution,
                project,
                orchestration,
            } => {
                if let Some(record) = self.record.as_mut() {
                    record.executions.push(ExecutionRef {
                        execution: execution.clone(),
                        project: project.clone(),
                        orchestration: orchestration.clone(),
                        created_at: ts,
                    });
                    // Launched: no decision is pending any more, a refusal no longer holds.
                    record.launch_request = None;
                    record.launch_refused = None;
                    record.updated_at = ts;
                }
            }
            TaskEvent::TaskDependencyAdded { depends_on } => {
                if self.task.as_ref() != Some(depends_on)
                    && let Some(record) = self.record.as_mut()
                {
                    record.depends_on.insert(depends_on.clone());
                    record.updated_at = ts;
                }
            }
            TaskEvent::TaskDependencyRemoved { depends_on } => {
                if let Some(record) = self.record.as_mut() {
                    record.depends_on.remove(depends_on);
                    record.updated_at = ts;
                }
            }
            TaskEvent::LaunchScheduled {
                at,
                orchestration,
                mode,
                repos,
            } => {
                self.scheduled = Some(ScheduledLaunch {
                    at: *at,
                    orchestration: orchestration.clone(),
                    mode: *mode,
                    repos: repos.clone(),
                    scheduled_at: ts,
                });
            }
            TaskEvent::LaunchUnscheduled { .. } => {
                self.scheduled = None;
            }
            TaskEvent::TaskProposed {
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
            TaskEvent::TaskProposalResolved { proposal, .. } => {
                self.proposals.remove(proposal);
            }
            TaskEvent::TaskClosed => {
                if let Some(record) = self.record.as_mut() {
                    record.closed_at = Some(ts);
                    record.updated_at = ts;
                }
                self.scheduled = None;
            }
            TaskEvent::TaskReopened => {
                if let Some(record) = self.record.as_mut() {
                    record.closed_at = None;
                    record.updated_at = ts;
                }
            }
            TaskEvent::WorkstreamLaunchRequested {
                orchestration,
                feedback,
            } => {
                if let Some(record) = self.record.as_mut() {
                    record.launch_request = Some(LaunchRequest {
                        orchestration: orchestration.clone(),
                        feedback: feedback.clone(),
                        requested_at: ts,
                    });
                    record.launch_refused = None;
                    record.updated_at = ts;
                }
            }
            TaskEvent::WorkstreamLaunchResolved { execution, reason } => {
                if let Some(record) = self.record.as_mut() {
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
            TaskEvent::WorkstreamProgressReported {
                execution,
                agent,
                note,
            } => {
                if let Some(record) = self.record.as_mut() {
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
            TaskEvent::WorkstreamMessageSent { .. } => {}
            TaskEvent::StallAlertDismissed { execution, alert } => {
                self.dismissed_alerts
                    .entry(execution.clone())
                    .or_default()
                    .insert(alert.clone());
            }
            TaskEvent::WorkstreamQuestionAsked {
                execution,
                request,
                agent,
                question,
            } => {
                if let Some(record) = self.record.as_mut() {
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
            TaskEvent::WorkstreamQuestionEscalated {
                request,
                reason,
                note,
            } => {
                if let Some(q) = self.question_mut(request)
                    && q.is_pending()
                    && q.escalated.is_none()
                {
                    q.escalated = Some(*reason);
                    q.escalation_note = note.clone();
                }
            }
            TaskEvent::WorkstreamQuestionAnswered {
                request,
                by,
                answer,
            } => {
                if let Some(q) = self.question_mut(request) {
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

    fn created(parent: Option<TaskParent>) -> TaskEvent {
        TaskEvent::TaskCreated {
            task: "t".into(),
            title: "Task".into(),
            projects: vec!["api".into(), "web".into(), "api".into()],
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
            parent,
        }
    }

    fn replay(events: Vec<TaskEvent>) -> TaskState {
        TaskState::replay(&envelopes(events))
    }

    #[test]
    fn projects_are_linked_once_and_in_order() {
        let record = replay(vec![created(None)]).record.unwrap();
        assert_eq!(record.projects, ["api".into(), "web".into()]);
        assert_eq!(record.main_project(), Some(&"api".into()));
        assert!(!record.is_workstream());
        let record = replay(vec![
            created(None),
            TaskEvent::ProjectsLinked {
                projects: vec!["web".into()],
            },
        ])
        .record
        .unwrap();
        assert_eq!(record.main_project(), Some(&"web".into()));
        let record = replay(vec![
            created(None),
            TaskEvent::ProjectsLinked { projects: vec![] },
        ])
        .record
        .unwrap();
        assert_eq!(record.main_project(), None);
    }

    #[test]
    fn events_before_the_creation_are_ignored() {
        let state = replay(vec![TaskEvent::TaskClosed]);
        assert!(state.task.is_none() && state.record.is_none());
    }

    #[test]
    fn a_workstream_follows_its_launch_and_progress() {
        let parent = Some(TaskParent::manual("api".into(), "mother".into()));
        let requested = TaskEvent::WorkstreamLaunchRequested {
            orchestration: Some("dev".into()),
            feedback: None,
        };
        let events = vec![
            created(parent),
            requested,
            TaskEvent::WorkstreamProgressReported {
                execution: "e9".into(),
                agent: "dev".into(),
                note: "schema done".into(),
            },
        ];
        let record = replay(events.clone()).record.unwrap();
        assert!(record.is_workstream());
        assert_eq!(
            record.launch_request.unwrap().orchestration.as_deref(),
            Some("dev")
        );
        assert_eq!(record.last_progress.unwrap().note, "schema done");

        let mut refused = events;
        refused.push(TaskEvent::WorkstreamLaunchResolved {
            execution: None,
            reason: Some("later".into()),
        });
        let record = replay(refused.clone()).record.unwrap();
        assert!(record.launch_request.is_none());
        assert_eq!(
            record.launch_refused.unwrap().reason.as_deref(),
            Some("later")
        );
        // Launched anyway: the refusal no longer holds.
        refused.push(TaskEvent::ExecutionCreated {
            execution: "e1".into(),
            project: "api".into(),
            orchestration: "dev".into(),
        });
        assert!(replay(refused).record.unwrap().launch_refused.is_none());
    }

    #[test]
    fn the_first_answer_to_a_question_wins() {
        let answered = |by: Option<&str>, answer: &str| TaskEvent::WorkstreamQuestionAnswered {
            request: "q1".into(),
            by: by.map(str::to_owned),
            answer: answer.into(),
        };
        let record = replay(vec![
            created(None),
            TaskEvent::WorkstreamQuestionAsked {
                execution: "e9".into(),
                request: "q1".into(),
                agent: "dev".into(),
                question: "Which route?".into(),
            },
            TaskEvent::WorkstreamQuestionEscalated {
                request: "q1".into(),
                reason: QuestionEscalation::Timeout,
                note: None,
            },
            answered(None, "/v2"),
            answered(Some("lead"), "/v1"),
        ])
        .record
        .unwrap();
        let q = &record.questions[0];
        assert_eq!(q.escalated, Some(QuestionEscalation::Timeout));
        assert_eq!(q.answer.as_deref(), Some("/v2"));
        assert_eq!(q.answered_by, None);
        assert!(!q.is_pending());
    }

    #[test]
    fn proposals_wait_until_resolved() {
        let proposed = |id: &str| TaskEvent::TaskProposed {
            proposal: id.into(),
            execution: "e1".into(),
            title: format!("Proposal {id}"),
            description: String::new(),
            success_criteria: vec![],
            proposed_by: "reviewer".into(),
            step: "review".into(),
        };
        let state = replay(vec![
            created(None),
            proposed("p1"),
            proposed("p2"),
            TaskEvent::TaskProposalResolved {
                proposal: "p1".into(),
                accepted_as: Some("t1".into()),
            },
        ]);
        assert_eq!(state.proposals.keys().collect::<Vec<_>>(), vec!["p2"]);
        assert_eq!(state.proposals["p2"].proposed_by, "reviewer");
    }

    #[test]
    fn a_task_does_not_wait_for_itself() {
        let record = replay(vec![
            created(None),
            TaskEvent::TaskDependencyAdded {
                depends_on: "t".into(),
            },
            TaskEvent::TaskDependencyAdded {
                depends_on: "a".into(),
            },
            TaskEvent::TaskDependencyAdded {
                depends_on: "b".into(),
            },
            TaskEvent::TaskDependencyRemoved {
                depends_on: "a".into(),
            },
        ])
        .record
        .unwrap();
        assert_eq!(record.depends_on, BTreeSet::from(["b".into()]));
    }

    #[test]
    fn closing_withdraws_the_scheduled_launch() {
        let at: Timestamp = "2030-01-01T08:00:00Z".parse().unwrap();
        let mut events = vec![
            created(None),
            TaskEvent::LaunchScheduled {
                at,
                orchestration: "default".into(),
                mode: WorkMode::Worktree,
                repos: None,
            },
        ];
        assert_eq!(replay(events.clone()).scheduled.unwrap().at, at);
        events.push(TaskEvent::TaskClosed);
        let closed = replay(events.clone());
        assert!(closed.scheduled.is_none());
        assert!(closed.record.unwrap().is_closed());
        events.push(TaskEvent::TaskReopened);
        assert!(!replay(events).record.unwrap().is_closed());
    }
}
