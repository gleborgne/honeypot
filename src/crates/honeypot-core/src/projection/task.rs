//! State of a task journal: the task, its executions, its planning, its proposals.
//!
//! The status of an execution lives in **its own** journal (one event = one line in a
//! single file), so the kanban column of a task is computed by combining this state
//! with the execution states: see [`super::TaskBoard::kanban_column`].

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Projection, TASK_POINTS, TaskPoint};
use crate::code::CodeStart;
use crate::event::{EventEnvelope, RunOrigin, TaskEvent, WorkMode};
use crate::{
    DocumentRecord, ExecutionId, ExecutionStatus, GroupId, ItemRecord, LaunchEnd, ProjectId,
    StepId, TaskId,
};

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
    /// What its agents and the human published, by name.
    pub documents: BTreeMap<String, DocumentRecord>,
    /// What the human wrote to the task and nobody took yet, oldest first.
    #[serde(default)]
    pub to_sort: Vec<UnsortedMessage>,
}

/// A message of the human the concierge has not settled yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnsortedMessage {
    pub id: String,
    pub text: String,
    pub at: Timestamp,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<LaunchEnd>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code: Vec<CodeStart>,
    pub scheduled_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskRecord {
    #[serde(default)]
    pub points: Vec<TaskPoint>,
    pub title: String,
    /// The projects the task covers, the main one first: the folders and repositories its
    /// agents can use. The linked ones, then on a [`super::TaskBoard`] those of the linked
    /// groups. Empty for a task without a project.
    pub projects: Vec<ProjectId>,
    /// The projects linked one by one.
    pub own_projects: Vec<ProjectId>,
    /// The linked groups: every project inside them is covered, now and later.
    pub groups: Vec<GroupId>,
    pub description: String,
    pub success_criteria: Vec<String>,
    pub ticket_url: Option<String>,
    pub external_content: bool,
    /// Tasks that must be done before this one can start (§8).
    pub depends_on: BTreeSet<TaskId>,
    /// Executions of the task, oldest first: those the human started and those their
    /// agents started below them ([`ExecutionRef::origin`]).
    pub executions: Vec<ExecutionRef>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// When the human closed the task (§8); `None` while it is open.
    #[serde(default)]
    pub closed_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionRef {
    pub execution: ExecutionId,
    /// The project whose configuration it runs with.
    pub project: ProjectId,
    pub orchestration: String,
    pub created_at: Timestamp,
    /// The agent that started it; `None` for a run of the human.
    #[serde(default)]
    pub origin: Option<RunOrigin>,
}

impl TaskRecord {
    /// The executions the human started, oldest first. Several may work at the same time.
    pub fn human_executions(&self) -> impl DoubleEndedIterator<Item = &ExecutionId> {
        self.executions
            .iter()
            .filter(|e| e.origin.is_none())
            .map(|e| &e.execution)
    }

    /// The execution of the human that says where the task stands, with its status: one that
    /// waits for them, else one that works, else one that is paused or queued, else the most
    /// recent. The most recent wins between equals. `None` when nothing was launched.
    pub fn leading_execution(
        &self,
        status_of: impl Fn(&ExecutionId) -> Option<ExecutionStatus>,
    ) -> Option<(&ExecutionId, ExecutionStatus)> {
        let latest = self.human_executions().next_back()?;
        self.human_executions()
            .filter_map(|id| {
                // The latest without a known state counts as queued; an older one is history.
                let queued = (id == latest).then_some(ExecutionStatus::Queued);
                let status = status_of(id).or(queued)?;
                Some((id, self.status_with_runs_below(id, status, &status_of)))
            })
            .max_by_key(|(_, status)| urgency(*status))
    }

    pub fn execution(&self, id: &ExecutionId) -> Option<&ExecutionRef> {
        self.executions.iter().find(|e| &e.execution == id)
    }

    /// Every run started below `execution`, at any level, oldest first.
    pub fn runs_below(&self, execution: &ExecutionId) -> Vec<&ExecutionRef> {
        // A run always comes after the one that started it.
        let mut above = BTreeSet::from([execution]);
        self.executions
            .iter()
            .filter(|e| {
                let below = e
                    .origin
                    .as_ref()
                    .is_some_and(|o| above.contains(&o.execution));
                if below {
                    above.insert(&e.execution);
                }
                below
            })
            .collect()
    }

    /// Status of the [`Self::leading_execution`], `None` when nothing was launched.
    pub fn current_status(
        &self,
        status_of: impl Fn(&ExecutionId) -> Option<ExecutionStatus>,
    ) -> Option<ExecutionStatus> {
        self.leading_execution(status_of).map(|(_, status)| status)
    }

    /// While `execution` works, a run below it that waits for the human makes it wait too.
    fn status_with_runs_below(
        &self,
        execution: &ExecutionId,
        status: ExecutionStatus,
        status_of: impl Fn(&ExecutionId) -> Option<ExecutionStatus>,
    ) -> ExecutionStatus {
        if status != ExecutionStatus::Running {
            return status;
        }
        self.runs_below(execution)
            .iter()
            .filter_map(|e| status_of(&e.execution))
            .find(|s| {
                matches!(
                    s,
                    ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview
                )
            })
            .unwrap_or(status)
    }

    /// A closed task (§8) is out of the kanban and of the default lists.
    pub fn is_closed(&self) -> bool {
        self.closed_at.is_some()
    }

    /// The main project: the first linked one.
    pub fn main_project(&self) -> Option<&ProjectId> {
        self.projects.first()
    }
}

/// How much an execution matters among those of its task: see [`TaskRecord::leading_execution`].
fn urgency(status: ExecutionStatus) -> u8 {
    match status {
        ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview => 3,
        ExecutionStatus::Running => 2,
        ExecutionStatus::Queued | ExecutionStatus::Paused | ExecutionStatus::PausedQuota => 1,
        ExecutionStatus::Succeeded
        | ExecutionStatus::Failed
        | ExecutionStatus::Cancelled
        | ExecutionStatus::Interrupted => 0,
    }
}

/// `ids` without repetitions, in order.
fn unique<T: Ord + Clone>(ids: &[T]) -> Vec<T> {
    let mut seen = BTreeSet::new();
    ids.iter()
        .filter(|id| seen.insert((*id).clone()))
        .cloned()
        .collect()
}

impl TaskState {
    fn item_mut(&mut self, document: &str, item: &str) -> Option<&mut ItemRecord> {
        if document == TASK_POINTS {
            let points = self.record.as_mut()?.points.iter_mut();
            return points.map(|p| &mut p.item).find(|i| i.id == item);
        }
        self.documents.get_mut(document)?.item_mut(item)
    }
}

impl Projection for TaskState {
    type Event = TaskEvent;
    const STATE_VERSION: u32 = 5;

    fn apply(&mut self, envelope: &EventEnvelope<TaskEvent>) {
        let ts = envelope.ts;
        match &envelope.event {
            TaskEvent::TaskCreated {
                task,
                title,
                projects,
                groups,
                description,
                success_criteria,
                ticket_url,
                external_content,
            } => {
                self.task = Some(task.clone());
                self.record = Some(TaskRecord {
                    title: title.clone(),
                    projects: unique(projects),
                    own_projects: unique(projects),
                    groups: unique(groups),
                    points: Vec::new(),
                    description: description.clone(),
                    success_criteria: success_criteria.clone(),
                    ticket_url: ticket_url.clone(),
                    external_content: *external_content,
                    depends_on: BTreeSet::new(),
                    executions: Vec::new(),
                    created_at: ts,
                    updated_at: ts,
                    closed_at: None,
                });
            }
            TaskEvent::PointAdded {
                text,
                review,
                replaces,
            } => {
                if let Some(record) = self.record.as_mut() {
                    if let Some(id) = replaces {
                        record.points.retain(|p| p.id != *id);
                        // A planned launch takes the point as it reads now.
                        let planned = self.scheduled.iter_mut().flat_map(|s| &mut s.points);
                        planned.filter(|p| *p == id).for_each(|p| *p = envelope.seq);
                    }
                    let point = TaskPoint::new(envelope.seq, ts, text, *review);
                    record.points.push(point);
                }
            }
            TaskEvent::PointsSubmitted { ids, execution } => {
                if let Some(record) = self.record.as_mut() {
                    for p in &mut record.points {
                        if ids.contains(&p.id) {
                            p.submitted = Some(execution.clone());
                        }
                    }
                }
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
            TaskEvent::ProjectsLinked { projects, groups } => {
                if let Some(record) = self.record.as_mut() {
                    record.projects = unique(projects);
                    record.own_projects = unique(projects);
                    record.groups = unique(groups);
                    record.updated_at = ts;
                }
            }
            TaskEvent::TaskDeleting => self.deleting = true,
            TaskEvent::ExecutionCreated {
                execution,
                project,
                orchestration,
                origin,
            } => {
                if let Some(record) = self.record.as_mut() {
                    record.executions.push(ExecutionRef {
                        execution: execution.clone(),
                        project: project.clone(),
                        orchestration: orchestration.clone(),
                        created_at: ts,
                        origin: origin.clone(),
                    });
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
                end,
                points,
                code,
            } => {
                self.scheduled = Some(ScheduledLaunch {
                    at: *at,
                    orchestration: orchestration.clone(),
                    mode: *mode,
                    repos: repos.clone(),
                    end: end.clone(),
                    points: points.clone(),
                    code: code.clone(),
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
            TaskEvent::Retired {} => {}
            TaskEvent::MessagePosted {
                id, text, to_sort, ..
            } => {
                if *to_sort {
                    self.to_sort.push(UnsortedMessage {
                        id: id.clone(),
                        text: text.clone(),
                        at: ts,
                    });
                }
            }
            TaskEvent::MessageSettled { id } => self.to_sort.retain(|m| m.id != *id),
            TaskEvent::StallAlertDismissed { execution, alert } => {
                self.dismissed_alerts
                    .entry(execution.clone())
                    .or_default()
                    .insert(alert.clone());
            }
            TaskEvent::DocumentPublished {
                document,
                kind,
                title,
                summary,
                version,
                by,
                items,
            } => {
                let record = self
                    .documents
                    .entry(document.clone())
                    .or_insert_with(|| DocumentRecord::new(ts, by));
                record.kind = *kind;
                record.title.clone_from(title);
                record.summary.clone_from(summary);
                record.version = *version;
                record.updated_by = by.clone();
                record.updated_at = ts;
                record.declare(ts, items);
            }
            TaskEvent::ItemUpdated {
                document,
                item,
                status,
                by,
                note,
                agent,
            } => {
                if let Some(record) = self.item_mut(document, item) {
                    record.update(ts, by, *status, note.as_ref(), agent.as_ref());
                }
            }
            TaskEvent::ItemCommented {
                document,
                item,
                text,
                by,
            } => {
                if let Some(record) = self.item_mut(document, item) {
                    record.comment(ts, by, text);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::test_util::envelopes;
    use crate::{Actor, AgentRef, DocumentKind, ItemSpec, ItemStatus};

    fn created() -> TaskEvent {
        TaskEvent::TaskCreated {
            task: "t".into(),
            title: "Task".into(),
            projects: vec!["api".into(), "web".into(), "api".into()],
            groups: vec![],
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
        }
    }

    fn replay(events: Vec<TaskEvent>) -> TaskState {
        TaskState::replay(&envelopes(events))
    }

    #[test]
    fn projects_are_linked_once_and_in_order() {
        let record = replay(vec![created()]).record.unwrap();
        assert_eq!(record.projects, ["api".into(), "web".into()]);
        assert_eq!(record.main_project(), Some(&"api".into()));
        let record = replay(vec![
            created(),
            TaskEvent::ProjectsLinked {
                projects: vec!["web".into()],
                groups: vec![],
            },
        ])
        .record
        .unwrap();
        assert_eq!(record.main_project(), Some(&"web".into()));
        let record = replay(vec![
            created(),
            TaskEvent::ProjectsLinked {
                projects: vec![],
                groups: vec![],
            },
        ])
        .record
        .unwrap();
        assert_eq!(record.main_project(), None);
    }

    #[test]
    fn a_message_waits_until_it_is_settled() {
        let written = |id: &str, to_sort| TaskEvent::MessagePosted {
            id: id.into(),
            by: Actor::Human,
            text: format!("text of {id}"),
            to_sort,
        };
        let mut events = vec![
            created(),
            written("m1", true),
            written("old", false),
            written("m2", true),
        ];
        let waiting = |events: &[TaskEvent]| -> Vec<String> {
            let state = replay(events.to_vec());
            state.to_sort.into_iter().map(|m| m.id).collect()
        };
        assert_eq!(waiting(&events), ["m1", "m2"]);
        events.push(TaskEvent::MessageSettled { id: "m1".into() });
        assert_eq!(waiting(&events), ["m2"]);
    }

    #[test]
    fn events_before_the_creation_are_ignored() {
        let state = replay(vec![TaskEvent::TaskClosed]);
        assert!(state.task.is_none() && state.record.is_none());
    }

    #[test]
    fn runs_started_by_agents_hang_below_the_run_of_the_human() {
        let run = |id: &str, parent: Option<&str>| TaskEvent::ExecutionCreated {
            execution: id.into(),
            project: "api".into(),
            orchestration: "dev".into(),
            origin: parent.map(|p| RunOrigin {
                execution: p.into(),
                agent: "lead-1".into(),
                key: id.into(),
                title: id.into(),
                prompt: "Do it.".into(),
            }),
        };
        let record = replay(vec![
            created(),
            run("old", None),
            run("old-child", Some("old")),
            run("root", None),
            run("child", Some("root")),
            run("grandchild", Some("child")),
        ])
        .record
        .unwrap();
        let humans: Vec<_> = record.human_executions().map(|e| e.as_str()).collect();
        assert_eq!(humans, ["old", "root"]);
        let below = |id: &str| -> Vec<String> {
            record
                .runs_below(&id.into())
                .iter()
                .map(|e| e.execution.to_string())
                .collect()
        };
        assert_eq!(below("root"), ["child", "grandchild"]);
        assert_eq!(below("old"), ["old-child"]);

        use ExecutionStatus as S;
        let status = |root: S| {
            record.current_status(move |e| {
                Some(match e.as_str() {
                    "root" => root,
                    "old" => S::Succeeded,
                    "grandchild" => S::WaitingAnswer,
                    _ => S::Running,
                })
            })
        };
        assert_eq!(status(S::Running), Some(S::WaitingAnswer));
        // A run that is over says so, whatever its children left behind.
        assert_eq!(status(S::Failed), Some(S::Failed));
    }

    #[test]
    fn among_runs_side_by_side_the_one_that_needs_the_human_most_leads() {
        use ExecutionStatus as S;
        let run = |id: &str| TaskEvent::ExecutionCreated {
            execution: id.into(),
            project: "api".into(),
            orchestration: "dev".into(),
            origin: None,
        };
        let record = replay(vec![created(), run("first"), run("second")])
            .record
            .unwrap();
        let leads = |first: Option<S>, second: Option<S>| {
            let (id, status) = record
                .leading_execution(|e| if e.as_str() == "first" { first } else { second })
                .unwrap();
            (id.to_string(), status)
        };
        let is = |id: &str, status| (id.to_owned(), status);
        // The older one still works: the task is not done.
        assert_eq!(
            leads(Some(S::Running), Some(S::Succeeded)),
            is("first", S::Running)
        );
        assert_eq!(
            leads(Some(S::WaitingReview), Some(S::Running)),
            is("first", S::WaitingReview)
        );
        assert_eq!(
            leads(Some(S::Paused), Some(S::Running)),
            is("second", S::Running)
        );
        // Equal, or both over: the most recent.
        assert_eq!(
            leads(Some(S::Running), Some(S::Running)),
            is("second", S::Running)
        );
        assert_eq!(
            leads(Some(S::Interrupted), Some(S::Succeeded)),
            is("second", S::Succeeded)
        );
        // Without a known state, only the latest counts as queued.
        assert_eq!(leads(None, None), is("second", S::Queued));
        assert_eq!(leads(None, Some(S::Failed)), is("second", S::Failed));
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
            created(),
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
    fn documents_keep_their_items_across_versions() {
        let me = Actor::Agent(AgentRef {
            execution: "e1".into(),
            agent: "auditor-1".into(),
        });
        let dev = AgentRef {
            execution: "e1".into(),
            agent: "dev-1".into(),
        };
        let item = |id: &str, title: &str| ItemSpec {
            id: id.into(),
            title: title.into(),
            severity: Some("high".into()),
        };
        let published = |version, items| TaskEvent::DocumentPublished {
            document: "audit".into(),
            kind: DocumentKind::Audit,
            title: "Audit".into(),
            summary: format!("Version {version}"),
            version,
            by: me.clone(),
            items,
        };
        let updated = |status, by: &Actor, agent: Option<&AgentRef>| TaskEvent::ItemUpdated {
            document: "audit".into(),
            item: "F1".into(),
            status,
            by: by.clone(),
            note: None,
            agent: agent.cloned(),
        };
        let state = replay(vec![
            created(),
            published(1, vec![item("F1", "Slow query"), item("F2", "Big images")]),
            updated(ItemStatus::Doing, &me, Some(&dev)),
            updated(ItemStatus::Done, &Actor::Agent(dev.clone()), None),
            TaskEvent::ItemCommented {
                document: "audit".into(),
                item: "F1".into(),
                text: "Nice".into(),
                by: Actor::Human,
            },
            published(2, vec![item("F1", "Slow login query")]),
        ]);
        let audit = &state.documents["audit"];
        assert_eq!((audit.version, audit.summary.as_str()), (2, "Version 2"));
        assert_eq!(audit.items.len(), 2, "a dropped line is not a dropped item");
        let f1 = audit.item("F1").unwrap();
        assert_eq!(
            (f1.title.as_str(), f1.status),
            ("Slow login query", ItemStatus::Done)
        );
        assert_eq!(f1.agent.as_ref(), Some(&dev));
        assert_eq!(f1.done_by, Some(Actor::Agent(dev)));
        assert_eq!(f1.log.len(), 3);
        let counts = audit.counts();
        assert_eq!((counts.total, counts.todo, counts.handled()), (2, 1, 1));
    }

    #[test]
    fn a_task_does_not_wait_for_itself() {
        let record = replay(vec![
            created(),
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
            created(),
            TaskEvent::LaunchScheduled {
                at,
                orchestration: "default".into(),
                mode: WorkMode::Worktree,
                repos: None,
                end: None,
                points: vec![],
                code: vec![],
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
