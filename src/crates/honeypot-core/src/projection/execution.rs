//! State of an execution journal.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::Projection;
use crate::event::{
    EventEnvelope, ExecutionEvent, HumanRequestKind, WorkMode, WorkspaceRepo, WorktreeRepo,
};
use crate::{AgentRunStatus, ExecutionStatus, Progress, RequestId, StepId, StepState, TaskId};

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
    /// The named worktrees agents asked for, oldest first.
    #[serde(default)]
    pub worktrees: Vec<WorktreeRecord>,
    /// "Go back before step X" requests, oldest first.
    #[serde(default)]
    pub rewinds: Vec<RewindRecord>,
    pub started_at: Option<Timestamp>,
    /// Time of the last journal event (every journaled event is durable).
    pub updated_at: Option<Timestamp>,
    /// Sequence number of the last journal event.
    #[serde(default)]
    pub last_seq: u64,
    /// Agents of the execution by running id (`dev-1`), as last journaled.
    #[serde(default)]
    pub agents: BTreeMap<String, AgentTrack>,
    /// What the stall rules need about the **current run** of each active step (spec §17,
    /// "Règles de blocage"): reset when the step starts again, dropped when it ends.
    #[serde(default)]
    pub step_runs: BTreeMap<StepId, StepRun>,
    /// Sequence number of the last `submit_verdict` call with the verdict `approved`.
    #[serde(default)]
    pub last_approved_seq: Option<u64>,
}

/// An agent of the execution: its step, definition name and scheduler status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTrack {
    pub step: StepId,
    /// Agent definition name (`dev`).
    pub name: String,
    /// Short name its parent gave it.
    #[serde(default)]
    pub label: Option<String>,
    pub status: AgentRunStatus,
    /// Its last report.
    #[serde(default)]
    pub progress: Option<Progress>,
}

/// Most tool calls waiting for their result kept per step run (a result usually follows
/// its call at once).
const MAX_OPEN_CALLS: usize = 64;
/// Most distinct error signatures kept per step run.
const MAX_ERROR_GROUPS: usize = 32;

/// The current run of a step, for the stall rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepRun {
    /// Tool calls without a result yet: `(call id, tool name)`, oldest first.
    #[serde(default)]
    pub open_calls: Vec<(String, String)>,
    /// Failed tool results, grouped by signature (see [`crate::stall::error_signature`]).
    #[serde(default)]
    pub errors: Vec<ErrorGroup>,
    /// Loop steps: the iteration that runs (`iteration N` of the engine).
    #[serde(default)]
    pub iteration: Option<u32>,
    /// Sequence number and time of the event that started that iteration.
    #[serde(default)]
    pub iteration_seq: u64,
    #[serde(default)]
    pub iteration_at: Option<Timestamp>,
}

/// One kind of tool error seen in a step run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorGroup {
    pub signature: String,
    pub tool: String,
    /// Running id of the agent that got it first.
    pub agent: String,
    pub count: u32,
    pub first_seq: u64,
    pub first_at: Timestamp,
    /// The first error text, shortened (not normalized).
    pub excerpt: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    pub mode: WorkMode,
    pub repos: Vec<WorkspaceRepo>,
}

/// A named worktree: one git worktree per repository, all on the same branch name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeRecord {
    pub name: String,
    /// Running id of the agent that asked for it.
    pub agent: Option<String>,
    pub repos: Vec<WorktreeRepo>,
    /// Everything it holds is merged: its folder is gone, its branch is still there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub integrated: bool,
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
        /// The agent that asks. Absent when the run itself asks.
        #[serde(default)]
        agent: Option<String>,
        #[serde(default)]
        options: Vec<String>,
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
            worktrees: Vec::new(),
            rewinds: Vec::new(),
            started_at: None,
            updated_at: None,
            last_seq: 0,
            agents: BTreeMap::new(),
            step_runs: BTreeMap::new(),
            last_approved_seq: None,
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

    fn set_step(
        &mut self,
        step: &StepId,
        state: StepState,
        reason: Option<String>,
        (seq, ts): (u64, Timestamp),
    ) {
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
        match state {
            StepState::Running | StepState::WaitingHuman => {
                if running_since.is_none() {
                    self.step_runs.insert(step.clone(), StepRun::default());
                }
            }
            StepState::Queued | StepState::Succeeded | StepState::Failed | StepState::Skipped => {
                self.step_runs.remove(step);
            }
        }
        if state == StepState::Running
            && let Some(n) = reason.as_deref().and_then(loop_iteration)
        {
            let run = self.step_runs.entry(step.clone()).or_default();
            run.iteration = Some(n);
            run.iteration_seq = seq;
            run.iteration_at = Some(ts);
        }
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

    fn tool_called(
        &mut self,
        step: &StepId,
        call_id: Option<&str>,
        tool: &str,
        input: &serde_json::Value,
        seq: u64,
    ) {
        if is_approval(tool, input) {
            self.last_approved_seq = Some(seq);
        }
        let (Some(call_id), Some(run)) = (call_id, self.step_runs.get_mut(step)) else {
            return;
        };
        if run.open_calls.len() >= MAX_OPEN_CALLS {
            run.open_calls.remove(0);
        }
        run.open_calls.push((call_id.to_owned(), tool.to_owned()));
    }

    fn tool_result(
        &mut self,
        step: &StepId,
        agent: &str,
        call_id: &str,
        failure: Option<&serde_json::Value>,
        at: (u64, Timestamp),
    ) {
        let (seq, ts) = at;
        let Some(run) = self.step_runs.get_mut(step) else {
            return;
        };
        let tool = run
            .open_calls
            .iter()
            .position(|(id, _)| id == call_id)
            .map(|at| run.open_calls.remove(at).1);
        let Some(output) = failure else {
            return;
        };
        let tool = tool.unwrap_or_default();
        let signature = crate::stall::error_signature(&tool, output);
        if let Some(group) = run.errors.iter_mut().find(|g| g.signature == signature) {
            group.count += 1;
            return;
        }
        if run.errors.len() >= MAX_ERROR_GROUPS {
            // Forget the rarest (then oldest) kind of error.
            if let Some(at) = run
                .errors
                .iter()
                .enumerate()
                .min_by_key(|(_, g)| (g.count, g.first_seq))
                .map(|(at, _)| at)
            {
                run.errors.remove(at);
            }
        }
        run.errors.push(ErrorGroup {
            signature,
            tool,
            agent: agent.to_owned(),
            count: 1,
            first_seq: seq,
            first_at: ts,
            excerpt: crate::stall::error_excerpt(output),
        });
    }
}

/// `iteration 3` (the reason the engine gives a loop step at each turn) → 3.
fn loop_iteration(reason: &str) -> Option<u32> {
    reason.strip_prefix("iteration ")?.trim().parse().ok()
}

/// A `submit_verdict` call (bare or MCP-prefixed name) with the verdict `approved`.
fn is_approval(tool: &str, input: &serde_json::Value) -> bool {
    tool.ends_with("submit_verdict")
        && input.get("verdict").and_then(serde_json::Value::as_str) == Some("approved")
}

impl Projection for ExecutionState {
    type Event = ExecutionEvent;
    /// Version 4: what the stall rules need (agents, step runs, last event).
    const STATE_VERSION: u32 = 5;

    fn apply(&mut self, envelope: &EventEnvelope<ExecutionEvent>) {
        let ts = envelope.ts;
        let seq = envelope.seq;
        self.updated_at = Some(ts);
        self.last_seq = seq;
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
            } => self.set_step(step, *state, reason.clone(), (seq, ts)),
            ExecutionEvent::ToolCall {
                step,
                tool,
                input,
                call_id,
                ..
            } => self.tool_called(step, call_id.as_deref(), tool, input, seq),
            ExecutionEvent::ToolResult {
                step,
                agent,
                call_id,
                output,
                is_error,
            } => self.tool_result(step, agent, call_id, is_error.then_some(output), (seq, ts)),
            ExecutionEvent::AgentRegistered {
                step,
                agent,
                name,
                label,
                ..
            } => {
                self.agents.insert(
                    agent.clone(),
                    AgentTrack {
                        step: step.clone(),
                        name: name.clone(),
                        label: label.clone(),
                        status: AgentRunStatus::Queued,
                        progress: None,
                    },
                );
            }
            ExecutionEvent::AgentStatusChanged { agent, status, .. } => {
                if let Some(track) = self.agents.get_mut(agent) {
                    track.status = *status;
                }
            }
            ExecutionEvent::AgentProgress {
                agent, progress, ..
            } => {
                if let Some(track) = self.agents.get_mut(agent) {
                    track.progress = Some(progress.clone());
                }
            }
            ExecutionEvent::AgentMessage { .. }
            | ExecutionEvent::AgentSessionStarted { .. }
            | ExecutionEvent::HarnessSessionId { .. }
            | ExecutionEvent::HumanMessage { .. }
            | ExecutionEvent::HumanMessageDelivered { .. }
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
                agent,
                options,
            } => {
                self.pending.insert(
                    request.clone(),
                    PendingRequest {
                        step: step.clone(),
                        kind: PendingKind::Human {
                            kind: *kind,
                            prompt: prompt.clone(),
                            agent: agent.clone(),
                            options: options.clone(),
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
            ExecutionEvent::WorktreeCreated { name, agent, repos } => {
                self.worktrees.retain(|w| w.name != *name);
                self.worktrees.push(WorktreeRecord {
                    name: name.clone(),
                    agent: agent.clone(),
                    repos: repos.clone(),
                    integrated: false,
                });
            }
            ExecutionEvent::WorktreeIntegrated { name, .. } => {
                if let Some(tree) = self.worktrees.iter_mut().find(|w| w.name == *name) {
                    tree.integrated = true;
                }
            }
            ExecutionEvent::WorktreeRemoved { name } => {
                self.worktrees.retain(|w| w.name != *name);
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
    use crate::event::{HumanAnswer, PermissionDecision};
    use crate::projection::test_util::envelopes;
    use crate::{Actor, KanbanColumn};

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
            agent: None,
            options: Vec::new(),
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
                    by: Actor::Human,
                    source: None,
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
