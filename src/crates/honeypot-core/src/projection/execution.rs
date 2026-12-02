//! State of an execution journal.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::Projection;
use crate::event::{EventEnvelope, ExecutionEvent, HumanRequestKind, WorkMode, WorkspaceRepo};
use crate::{ExecutionStatus, RequestId, StepId, StepState, TaskId};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionState {
    pub task: Option<TaskId>,
    /// Frozen configuration of the `Started` event (`null` before it).
    pub resolved_config: serde_json::Value,
    /// Last status set by a `StatusChanged` event. See [`ExecutionState::status`]
    /// for the status shown to the user.
    pub lifecycle: ExecutionStatus,
    pub status_reason: Option<String>,
    pub steps: BTreeMap<StepId, StepRecord>,
    /// Questions, review gates and permission requests not answered yet.
    pub pending: BTreeMap<RequestId, PendingRequest>,
    pub artifacts: Vec<ArtifactRecord>,
    pub checkpoints: Vec<CheckpointRecord>,
    pub restores: Vec<RestoreRecord>,
    /// Where the agents work (`WorkspacePrepared`), once known.
    #[serde(default)]
    pub workspace: Option<WorkspaceRecord>,
    /// "Go back before step X" requests, oldest first.
    #[serde(default)]
    pub rewinds: Vec<RewindRecord>,
    pub started_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    pub mode: WorkMode,
    pub repos: Vec<WorkspaceRepo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RewindRecord {
    pub to: StepId,
    pub forced: bool,
    pub seq: u64,
    pub rewound_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepRecord {
    pub state: StepState,
    pub reason: Option<String>,
    pub updated_at: Timestamp,
    /// When the step last went running (or straight to waiting for a human); `None` while
    /// it never started (queued, or skipped without running).
    #[serde(default)]
    pub started_at: Option<Timestamp>,
    /// When it ended (succeeded, failed, skipped); `None` while it runs or waits.
    #[serde(default)]
    pub ended_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingRequest {
    pub step: StepId,
    pub kind: PendingKind,
    /// Sequence number of the event that opened the request.
    pub seq: u64,
    pub requested_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PendingKind {
    Human {
        kind: HumanRequestKind,
        prompt: String,
    },
    Permission {
        agent: String,
        tool: String,
        input: serde_json::Value,
    },
}

impl PendingKind {
    /// Execution status while this request is pending (§8).
    pub fn waiting_status(&self) -> ExecutionStatus {
        match self {
            Self::Human { kind, .. } => kind.waiting_status(),
            Self::Permission { .. } => ExecutionStatus::WaitingAnswer,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactRecord {
    pub step: StepId,
    pub name: String,
    pub seq: u64,
    pub written_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckpointRecord {
    pub step: StepId,
    pub repo: String,
    pub git_ref: String,
    pub seq: u64,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestoreRecord {
    pub step: StepId,
    pub repo: String,
    pub git_ref: String,
    pub safety_ref: Option<String>,
    pub seq: u64,
    pub restored_at: Timestamp,
}

impl Default for ExecutionState {
    fn default() -> Self {
        Self {
            task: None,
            resolved_config: serde_json::Value::Null,
            lifecycle: ExecutionStatus::Queued,
            status_reason: None,
            steps: BTreeMap::new(),
            pending: BTreeMap::new(),
            artifacts: Vec::new(),
            checkpoints: Vec::new(),
            restores: Vec::new(),
            workspace: None,
            rewinds: Vec::new(),
            started_at: None,
            updated_at: None,
        }
    }
}

impl ExecutionState {
    /// Status shown to the user, which drives the kanban column.
    ///
    /// While the execution is active (queued, running or waiting), pending human
    /// requests decide: any non-review request → `WaitingAnswer` (it blocks work in
    /// progress), otherwise a review gate → `WaitingReview`. Other statuses (paused,
    /// interrupted, terminal) win over pending requests.
    pub fn status(&self) -> ExecutionStatus {
        use ExecutionStatus as S;
        match self.lifecycle {
            S::Queued | S::Running | S::WaitingAnswer | S::WaitingReview => {
                let waiting = self.pending.values().map(|p| p.kind.waiting_status());
                let mut status = None;
                for w in waiting {
                    if w == S::WaitingAnswer {
                        return S::WaitingAnswer;
                    }
                    status = Some(w);
                }
                status.unwrap_or(self.lifecycle)
            }
            other => other,
        }
    }

    pub fn is_finished(&self) -> bool {
        matches!(
            self.lifecycle,
            ExecutionStatus::Succeeded | ExecutionStatus::Failed | ExecutionStatus::Cancelled
        )
    }

    fn set_step(&mut self, step: &StepId, state: StepState, reason: Option<String>, ts: Timestamp) {
        let active = |s: StepState| matches!(s, StepState::Running | StepState::WaitingHuman);
        let previous = self.steps.get(step);
        // The start of the current run: kept while the step stays active (running <->
        // waiting for a human), new when it starts again (a loop turn, a rewind).
        let running_since = previous
            .filter(|p| active(p.state))
            .and_then(|p| p.started_at);
        let (started_at, ended_at) = match state {
            StepState::Queued => (None, None),
            StepState::Running | StepState::WaitingHuman => (running_since.or(Some(ts)), None),
            StepState::Succeeded | StepState::Failed | StepState::Skipped => {
                // Ended twice in a row (a late result): the first run's start stays.
                let started = running_since.or_else(|| {
                    previous
                        .filter(|p| p.ended_at.is_some())
                        .and_then(|p| p.started_at)
                });
                (started, Some(ts))
            }
        };
        self.steps.insert(
            step.clone(),
            StepRecord {
                state,
                reason,
                updated_at: ts,
                started_at,
                ended_at,
            },
        );
    }
}

impl Projection for ExecutionState {
    type Event = ExecutionEvent;
    const STATE_VERSION: u32 = 3;

    fn apply(&mut self, envelope: &EventEnvelope<ExecutionEvent>) {
        let ts = envelope.ts;
        let seq = envelope.seq;
        self.updated_at = Some(ts);
        match &envelope.event {
            ExecutionEvent::Started {
                task,
                resolved_config,
            } => {
                self.task = Some(task.clone());
                self.resolved_config = resolved_config.clone();
                self.started_at = Some(ts);
            }
            ExecutionEvent::StepStateChanged {
                step,
                state,
                reason,
            } => self.set_step(step, *state, reason.clone(), ts),
            ExecutionEvent::AgentMessage { .. }
            | ExecutionEvent::ToolCall { .. }
            | ExecutionEvent::AgentRegistered { .. }
            | ExecutionEvent::AgentStatusChanged { .. }
            | ExecutionEvent::AgentSessionStarted { .. }
            | ExecutionEvent::HarnessSessionId { .. }
            | ExecutionEvent::HumanMessage { .. }
            | ExecutionEvent::HumanMessageDelivered { .. }
            | ExecutionEvent::ToolResult { .. }
            | ExecutionEvent::AgentTurnCompleted { .. }
            | ExecutionEvent::AgentError { .. } => {
                // Timeline only: read from the journal, not kept in the state.
            }
            ExecutionEvent::ArtifactWritten { step, name } => {
                // Writing the same artifact again replaces it.
                self.artifacts
                    .retain(|a| !(a.step == *step && a.name == *name));
                self.artifacts.push(ArtifactRecord {
                    step: step.clone(),
                    name: name.clone(),
                    seq,
                    written_at: ts,
                });
            }
            ExecutionEvent::Checkpoint {
                step,
                repo,
                git_ref,
            } => self.checkpoints.push(CheckpointRecord {
                step: step.clone(),
                repo: repo.clone(),
                git_ref: git_ref.clone(),
                seq,
                created_at: ts,
            }),
            ExecutionEvent::StatusChanged { status, reason } => {
                self.lifecycle = *status;
                self.status_reason.clone_from(reason);
                if self.is_finished() {
                    // Nobody will answer requests of a finished execution.
                    self.pending.clear();
                }
            }
            ExecutionEvent::PermissionRequested {
                request,
                step,
                agent,
                tool,
                input,
            } => {
                self.pending.insert(
                    request.clone(),
                    PendingRequest {
                        step: step.clone(),
                        kind: PendingKind::Permission {
                            agent: agent.clone(),
                            tool: tool.clone(),
                            input: input.clone(),
                        },
                        seq,
                        requested_at: ts,
                    },
                );
            }
            ExecutionEvent::HumanRequested {
                request,
                step,
                kind,
                prompt,
            } => {
                self.pending.insert(
                    request.clone(),
                    PendingRequest {
                        step: step.clone(),
                        kind: PendingKind::Human {
                            kind: *kind,
                            prompt: prompt.clone(),
                        },
                        seq,
                        requested_at: ts,
                    },
                );
            }
            ExecutionEvent::PermissionAnswered { request, .. }
            | ExecutionEvent::HumanAnswered { request, .. } => {
                self.pending.remove(request);
            }
            ExecutionEvent::CheckpointRestored {
                step,
                repo,
                git_ref,
                safety_ref,
            } => self.restores.push(RestoreRecord {
                step: step.clone(),
                repo: repo.clone(),
                git_ref: git_ref.clone(),
                safety_ref: safety_ref.clone(),
                seq,
                restored_at: ts,
            }),
            ExecutionEvent::WorkspacePrepared { mode, repos } => {
                self.workspace = Some(WorkspaceRecord {
                    mode: *mode,
                    repos: repos.clone(),
                });
            }
            ExecutionEvent::RequestsWithdrawn { requests, .. } => {
                for request in requests {
                    self.pending.remove(request);
                }
            }
            ExecutionEvent::Rewound { to, forced } => self.rewinds.push(RewindRecord {
                to: to.clone(),
                forced: *forced,
                seq,
                rewound_at: ts,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KanbanColumn;
    use crate::event::{HumanAnswer, PermissionDecision};
    use crate::projection::test_util::envelopes;

    fn started() -> ExecutionEvent {
        ExecutionEvent::Started {
            task: "t".into(),
            resolved_config: serde_json::json!({"steps": ["spec"]}),
        }
    }

    fn running() -> ExecutionEvent {
        ExecutionEvent::StatusChanged {
            status: ExecutionStatus::Running,
            reason: None,
        }
    }

    fn ask(kind: HumanRequestKind) -> ExecutionEvent {
        ExecutionEvent::HumanRequested {
            request: "r".into(),
            step: "spec".into(),
            kind,
            prompt: "?".into(),
        }
    }

    fn column(events: Vec<ExecutionEvent>) -> KanbanColumn {
        let state = ExecutionState::replay(&envelopes(events));
        KanbanColumn::from_execution(Some(state.status()))
    }

    #[test]
    fn kanban_mapping_follows_spec_section_8() {
        assert_eq!(column(vec![started()]), KanbanColumn::InProgress);
        assert_eq!(column(vec![started(), running()]), KanbanColumn::InProgress);
        assert_eq!(
            column(vec![started(), running(), ask(HumanRequestKind::Review)]),
            KanbanColumn::ToReview
        );
        for kind in [
            HumanRequestKind::Question,
            HumanRequestKind::AskHuman,
            HumanRequestKind::LoopMax,
            HumanRequestKind::StepFailure,
        ] {
            assert_eq!(
                column(vec![started(), running(), ask(kind)]),
                KanbanColumn::WaitingAnswer,
                "{kind:?}"
            );
        }
        let permission = ExecutionEvent::PermissionRequested {
            request: "p".into(),
            step: "spec".into(),
            agent: "dev".into(),
            tool: "Bash".into(),
            input: serde_json::json!({"command": "rm -rf target"}),
        };
        assert_eq!(
            column(vec![started(), running(), permission.clone()]),
            KanbanColumn::WaitingAnswer
        );
        // A question beats a review gate: work is blocked.
        assert_eq!(
            column(vec![
                started(),
                running(),
                ask(HumanRequestKind::Review),
                permission.clone()
            ]),
            KanbanColumn::WaitingAnswer
        );
        // Answering removes the request.
        assert_eq!(
            column(vec![
                started(),
                running(),
                permission,
                ExecutionEvent::PermissionAnswered {
                    request: "p".into(),
                    decision: PermissionDecision::AllowOnce,
                }
            ]),
            KanbanColumn::InProgress
        );
        assert_eq!(
            column(vec![
                started(),
                running(),
                ask(HumanRequestKind::Review),
                ExecutionEvent::HumanAnswered {
                    request: "r".into(),
                    answer: HumanAnswer::Approve { comment: None },
                },
                ExecutionEvent::StatusChanged {
                    status: ExecutionStatus::Succeeded,
                    reason: None,
                }
            ]),
            KanbanColumn::Done
        );
        // Paused for quota wins over a pending question.
        assert_eq!(
            column(vec![
                started(),
                ask(HumanRequestKind::Question),
                ExecutionEvent::StatusChanged {
                    status: ExecutionStatus::PausedQuota,
                    reason: Some("claude quota".into()),
                }
            ]),
            KanbanColumn::PausedQuota
        );
        // Explicit waiting status without a request is honored.
        assert_eq!(
            column(vec![
                started(),
                ExecutionEvent::StatusChanged {
                    status: ExecutionStatus::WaitingAnswer,
                    reason: None,
                }
            ]),
            KanbanColumn::WaitingAnswer
        );
    }

    #[test]
    fn human_pause_wins_and_withdrawn_requests_leave() {
        let paused = ExecutionEvent::StatusChanged {
            status: ExecutionStatus::Paused,
            reason: None,
        };
        let state = ExecutionState::replay(&envelopes(vec![
            started(),
            running(),
            ask(HumanRequestKind::Question),
            paused,
        ]));
        assert_eq!(state.status(), ExecutionStatus::Paused);
        assert_eq!(
            KanbanColumn::from_execution(Some(state.status())),
            KanbanColumn::InProgress
        );
        let state = ExecutionState::replay(&envelopes(vec![
            started(),
            running(),
            ask(HumanRequestKind::Question),
            ExecutionEvent::RequestsWithdrawn {
                requests: vec!["r".into()],
                reason: Some("step cancelled".into()),
            },
            ExecutionEvent::Rewound {
                to: "spec".into(),
                forced: false,
            },
        ]));
        assert!(state.pending.is_empty());
        assert_eq!(state.status(), ExecutionStatus::Running);
        assert_eq!(state.rewinds.len(), 1);
    }

    #[test]
    fn records_steps_artifacts_and_checkpoints() {
        let state = ExecutionState::replay(&envelopes(vec![
            started(),
            ExecutionEvent::StepStateChanged {
                step: "spec".into(),
                state: StepState::Running,
                reason: None,
            },
            ExecutionEvent::Checkpoint {
                step: "spec".into(),
                repo: "app".into(),
                git_ref: "refs/honeypot/e/spec".into(),
            },
            ExecutionEvent::ArtifactWritten {
                step: "spec".into(),
                name: "spec.md".into(),
            },
            ExecutionEvent::ArtifactWritten {
                step: "spec".into(),
                name: "spec.md".into(),
            },
            ExecutionEvent::StepStateChanged {
                step: "spec".into(),
                state: StepState::Succeeded,
                reason: None,
            },
            ExecutionEvent::CheckpointRestored {
                step: "spec".into(),
                repo: "app".into(),
                git_ref: "refs/honeypot/e/spec".into(),
                safety_ref: Some("refs/honeypot/e/safety-1".into()),
            },
        ]));
        assert_eq!(state.task, Some(TaskId::from("t")));
        assert_eq!(
            state.steps[&StepId::from("spec")].state,
            StepState::Succeeded
        );
        assert_eq!(state.artifacts.len(), 1);
        assert_eq!(state.artifacts[0].seq, 5);
        assert_eq!(state.checkpoints.len(), 1);
        assert_eq!(state.restores.len(), 1);
    }

    #[test]
    fn step_times_follow_its_runs() {
        let step = |state| ExecutionEvent::StepStateChanged {
            step: "build".into(),
            state,
            reason: None,
        };
        let events = envelopes(vec![
            started(),                     // 1
            step(StepState::Queued),       // 2
            step(StepState::Running),      // 3
            step(StepState::WaitingHuman), // 4
            step(StepState::Running),      // 5
            step(StepState::Succeeded),    // 6
            step(StepState::Running),      // 7: a second loop turn
        ]);
        let at = |seq: usize| events[seq - 1].ts;
        let record =
            |n: usize| ExecutionState::replay(&events[..n]).steps[&StepId::from("build")].clone();

        assert_eq!(record(2).started_at, None);
        assert_eq!(record(4).started_at, Some(at(3)));
        assert_eq!(record(4).ended_at, None);
        let done = record(6);
        assert_eq!(done.started_at, Some(at(3)));
        assert_eq!(done.ended_at, Some(at(6)));
        let again = record(7);
        assert_eq!(again.started_at, Some(at(7)));
        assert_eq!(again.ended_at, None);
    }
}
