//! State of a task journal: the task, its executions, its planning, its proposals.
//!
//! The status of an execution lives in **its own** journal (one event = one line in a
//! single file), so the kanban column of a task is computed by combining this state
//! with the execution states: see [`super::TaskBoard::kanban_column`].

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{
    BatchEntry, Delivered, OpenSending, Projection, Standing, TASK_POINTS, TaskPoint,
    WithdrawnPoint,
};
use crate::agent_review::{AgentReview, PastReview};
use crate::code::CodeStart;
use crate::document::Publication;
use crate::event::{EventEnvelope, RunOrigin, TaskEvent, WorkMode};
use crate::{
    AgentRef, DocumentRecord, ExecutionId, ExecutionStatus, GroupId, ItemRecord, LaunchEnd,
    ProjectId, StepId, TaskFollows, TaskId,
};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskState {
    #[serde(default)]
    pub edition: crate::edition::Edition,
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
    /// Points about to go out, nothing says yet how it ended.
    #[serde(default)]
    pub sending: Vec<OpenSending>,
    /// The last batches of work, latest last. `logbook_more`: how many are older.
    #[serde(default)]
    pub logbook: Vec<BatchEntry>,
    #[serde(default)]
    pub logbook_more: u32,
    #[serde(default)]
    pub standing: Option<Standing>,
    /// By run of the human: the end of its last batch. Nothing before enters the logbook again.
    #[serde(default)]
    pub batches_until: BTreeMap<ExecutionId, Timestamp>,
    /// What the human answered to the team offered from a plan, by document.
    #[serde(default)]
    pub team_answers: BTreeMap<String, TeamAnswer>,
    /// The ids of what the human wrote to the task: see [`crate::sent`].
    #[serde(default)]
    pub sent: BTreeSet<String>,
}

/// The last answer to an offer of several agents. A newer version of the plan is offered again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamAnswer {
    pub version: u32,
    /// Several agents, or one.
    pub start: bool,
    pub at: Timestamp,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_review: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code: Vec<CodeStart>,
    pub scheduled_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskRecord {
    #[serde(default)]
    pub points: Vec<TaskPoint>,
    /// What the human took back: shown and counted nowhere, kept to be given back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub withdrawn: Vec<WithdrawnPoint>,
    /// The points of another task it was made of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<TaskFollows>,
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
    /// When the human put the task aside; `None` once they act on it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_at: Option<Timestamp>,
    /// When it comes back by itself; `None`: only when they act on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<Timestamp>,
    /// When the human pinned the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_at: Option<Timestamp>,
    /// The last review by an agent, running or not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_review: Option<AgentReview>,
    /// Every review by an agent, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agent_reviews: Vec<PastReview>,
    /// The run an agent reviews as soon as its work is ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_review_asked: Option<ExecutionId>,
    /// The merges and the pull requests of its work, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deliveries: Vec<Delivered>,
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
    /// The first words of the human, for a conversation opened with one more agent.
    #[serde(default)]
    pub chat: Option<String>,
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
    /// The human acts on the task: it is no longer put aside.
    fn wake(&mut self) {
        if let Some(record) = self.record.as_mut() {
            record.snoozed_at = None;
            record.snoozed_until = None;
        }
    }

    /// A copy without what fills its own screens only: its documents and its logbook.
    pub fn for_board(&self) -> Self {
        Self {
            task: self.task.clone(),
            record: self.record.clone(),
            scheduled: self.scheduled.clone(),
            proposals: self.proposals.clone(),
            dismissed_alerts: self.dismissed_alerts.clone(),
            deleting: self.deleting,
            ..Self::default()
        }
    }

    fn point_named(&mut self, document: &str, id: &str) -> Option<&mut TaskPoint> {
        let record = self.record.as_mut().filter(|_| document == TASK_POINTS)?;
        record.point_mut(id)
    }

    fn item_mut(&mut self, document: &str, item: &str) -> Option<&mut ItemRecord> {
        if document == TASK_POINTS {
            return Some(&mut self.point_named(document, item)?.item);
        }
        self.documents.get_mut(document)?.item_mut(item)
    }
}

impl Projection for TaskState {
    type Event = TaskEvent;
    /// Version 10: the review by an agent. Version 11: the answers to the teams offered.
    /// Version 12: an agent that comes late changes nothing to a point, and a question knows its
    /// run.
    /// Version 13: the answers on their way to another agent, where a point comes from, and the
    /// promise of a point meant for the review.
    /// Version 14: the promise of a point whose mark changed, a point the human judged belongs to
    /// no agent, and a question whose answer was taken back may be asked otherwise.
    /// Version 15: the tasks the human put aside.
    /// Version 17: what the documents ask the human to try. Version 18: what the human wrote.
    const STATE_VERSION: u32 = 18;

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
                    withdrawn: Vec::new(),
                    follows: None,
                    description: description.clone(),
                    success_criteria: success_criteria.clone(),
                    ticket_url: ticket_url.clone(),
                    external_content: *external_content,
                    depends_on: BTreeSet::new(),
                    executions: Vec::new(),
                    created_at: ts,
                    updated_at: ts,
                    closed_at: None,
                    snoozed_at: None,
                    snoozed_until: None,
                    pinned_at: None,
                    agent_review: None,
                    agent_reviews: Vec::new(),
                    agent_review_asked: None,
                    deliveries: Vec::new(),
                });
            }
            TaskEvent::PointAdded {
                text,
                review,
                replaces,
                place,
                came_from,
                remark,
            } => {
                if let Some(record) = self.record.as_mut() {
                    let place = place.as_deref();
                    let point =
                        record.write_point(envelope.seq, ts, text, *review, *replaces, place);
                    point.came_from = point.came_from.or(*came_from);
                    point.remark = point.remark.take().or_else(|| remark.clone());
                }
            }
            TaskEvent::PointRemoved { id } => self.remove_point(ts, *id),
            TaskEvent::PointChanged(changed) => self.change_point(ts, changed),
            TaskEvent::PointsOrdered(ordered) => {
                if let Some(record) = self.record.as_mut() {
                    record.order_points(&ordered.ids);
                }
            }
            TaskEvent::PointsPromised(promised) => {
                if let Some(record) = self.record.as_mut() {
                    record.promise_points(promised);
                }
            }
            TaskEvent::PointsReceived(received) => {
                let by = AgentRef {
                    execution: received.execution.clone(),
                    agent: received.agent.clone(),
                };
                for id in &received.ids {
                    let record = self.record.as_mut();
                    if let Some(point) = record.and_then(|r| r.point_mut(&id.to_string())) {
                        point.receive(ts, &by);
                    }
                }
            }
            TaskEvent::TaskFollows(follows) => {
                if let Some(record) = self.record.as_mut() {
                    record.follows = Some(follows.clone());
                }
            }
            TaskEvent::PointsSubmitted {
                ids,
                execution,
                sending,
                settles,
            } => {
                self.wake();
                self.points_submitted(ts, ids, execution, sending.as_ref(), settles.as_ref());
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
                chat,
            } => {
                if let Some(record) = self.record.as_mut() {
                    record.executions.push(ExecutionRef {
                        execution: execution.clone(),
                        project: project.clone(),
                        orchestration: orchestration.clone(),
                        created_at: ts,
                        origin: origin.clone(),
                        chat: chat.clone(),
                    });
                    record.updated_at = ts;
                }
                if origin.is_none() {
                    self.wake();
                    self.announced_run(execution, project, orchestration);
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
                agent_review,
                code,
            } => {
                let record = self.record.as_ref();
                self.scheduled = Some(ScheduledLaunch {
                    at: *at,
                    orchestration: orchestration.clone(),
                    mode: *mode,
                    repos: repos.clone(),
                    end: end.clone(),
                    points: record.map_or_else(Vec::new, |r| r.point_ids(points)),
                    agent_review: *agent_review,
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
                    record.snoozed_at = None;
                    record.snoozed_until = None;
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
            TaskEvent::TaskSnoozed { until } => {
                if let Some(record) = self.record.as_mut() {
                    record.snoozed_at = Some(ts);
                    record.snoozed_until = *until;
                }
            }
            TaskEvent::TaskUnsnoozed => self.wake(),
            TaskEvent::TaskPinned => {
                if let Some(record) = self.record.as_mut() {
                    record.pinned_at = Some(ts);
                }
            }
            TaskEvent::TaskUnpinned => {
                if let Some(record) = self.record.as_mut() {
                    record.pinned_at = None;
                }
            }
            TaskEvent::Retired {} => {}
            TaskEvent::MessagePosted {
                id,
                by,
                text,
                to_sort,
            } => {
                self.sent.insert(id.clone());
                if *by == crate::document::Actor::Human {
                    self.wake();
                }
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
                execution,
                step,
                code,
                questions,
                tries,
            } => {
                let record = self
                    .documents
                    .entry(document.clone())
                    .or_insert_with(|| DocumentRecord::new(ts, by));
                record.publish(
                    ts,
                    &Publication {
                        kind: *kind,
                        title,
                        summary,
                        version: *version,
                        by,
                        items,
                        execution: execution.as_ref(),
                        step: step.as_ref(),
                        code: code.as_deref(),
                        questions,
                        tries,
                    },
                );
            }
            TaskEvent::DocumentQuestionAnswered(answered) => {
                self.wake();
                if let Some(record) = self.documents.get_mut(&answered.document) {
                    record.answer(ts, answered);
                }
            }
            TaskEvent::DocumentAnswerDelivery(delivery) => {
                if let Some(record) = self.documents.get_mut(&delivery.document) {
                    record.answer_sent(ts, delivery);
                }
            }
            TaskEvent::DocumentDiscussed(discussed) => {
                if let Some(record) = self.documents.get_mut(&discussed.document) {
                    record.discussed(ts, discussed);
                }
            }
            TaskEvent::DocumentTryAnswered(answered) => {
                if let Some(record) = self.documents.get_mut(&answered.document) {
                    record.tried(ts, answered);
                }
            }
            TaskEvent::ItemUpdated {
                document,
                item,
                status,
                by,
                note,
                agent,
            } => {
                let record = self.record.as_ref();
                if record.is_some_and(|r| r.is_too_late(document, item, by)) {
                    return;
                }
                if let Some(point) = self.point_named(document, item) {
                    point.update(ts, by, *status, note.as_ref(), agent.as_ref());
                } else if let Some(record) = self.item_mut(document, item) {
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
            TaskEvent::SummaryEdited(edition) => self.edition = edition.clone(),
            TaskEvent::BatchClosed(closed) => self.batch_closed(closed),
            TaskEvent::BatchNoted(noted) => self.batch_noted(noted, ts),
            TaskEvent::AgentReview(event) => {
                if let Some(record) = self.record.as_mut() {
                    record.agent_review_changed(ts, event);
                }
            }
            TaskEvent::WorkDelivered(work) => {
                if let Some(record) = self.record.as_mut() {
                    let work = work.clone();
                    record.deliveries.push(Delivered { at: ts, work });
                }
            }
            TaskEvent::TeamAnswered {
                document,
                version,
                start,
            } => {
                let answer = TeamAnswer {
                    version: *version,
                    start: *start,
                    at: ts,
                };
                self.team_answers.insert(document.clone(), answer);
            }
        }
    }
}

#[cfg(test)]
mod tests;
