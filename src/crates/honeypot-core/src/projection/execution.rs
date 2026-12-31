//! State of an execution journal.

mod records;
pub use records::{ArtifactRecord, CheckpointRecord, RestoreRecord};

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::pulse::doer;
use super::suggestion;
use super::{
    AccountsInUse, AgentPulse, Coordination, Gates, MailRecord, PointMarks, Projection, TeamSeen,
    Tokens, WorkSeen,
};
use crate::event::{
    EventEnvelope, ExecutionEvent, HumanRequestKind, WorkMode, WorkspaceRepo, WorktreeRepo,
};
use crate::{
    AgentRole, AgentRunStatus, ExecutionStatus, HarnessKind, Progress, RequestId, StepId,
    StepState, TaskId,
};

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
    /// Messages between agents: those that wait, and every request.
    #[serde(default)]
    pub mail: Vec<MailRecord>,
    /// How much the agents talked to each other.
    #[serde(default)]
    pub coordination: Coordination,
    /// The accounts its agents work under.
    #[serde(default)]
    pub accounts: AccountsInUse,
    /// The code around the `human_gate` steps.
    #[serde(default)]
    pub gates: Gates,
    /// The code of the points.
    #[serde(default)]
    pub point_marks: PointMarks,
    /// What its agents used, turn by turn.
    #[serde(default)]
    pub tokens: Tokens,
    /// The tests, the files and the tries of its agents.
    #[serde(default)]
    pub work: WorkSeen,
    /// Who shares a file, what was handed back, who failed.
    #[serde(default)]
    pub team: TeamSeen,
    pub requests: BTreeMap<String, super::requests::RequestHistory>,
    /// An agent went back to work after the end of the run, last at this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed_at: Option<Timestamp>,
}

/// An agent of the execution: its step, definition name and scheduler status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTrack {
    pub step: StepId,
    /// Agent definition name (`dev`).
    pub name: String,
    /// Short name its parent gave it, else the one it took.
    #[serde(default)]
    pub label: Option<String>,
    pub role: AgentRole,
    #[serde(default)]
    pub repo: Option<String>,
    /// Running id of the agent that created it.
    #[serde(default)]
    pub parent: Option<String>,
    /// Named worktree it works in (`None`: the workspace of the run).
    #[serde(default)]
    pub worktree: Option<String>,
    /// What runs it, once known: a session started, or its parent chose it.
    #[serde(default)]
    pub harness: Option<HarnessKind>,
    pub status: AgentRunStatus,
    /// Its last report.
    #[serde(default)]
    pub progress: Option<Progress>,
    /// The one of before the last message, until this turn has its own or ends without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earlier_plan: Option<Progress>,
    /// What it does, as its events show it.
    #[serde(default)]
    pub pulse: AgentPulse,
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
    /// All of them are checks that failed: [`WorkSeen`] follows them closer.
    #[serde(default)]
    pub check: bool,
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
        /// The files a gate shows that nobody wrote.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        missing: Vec<String>,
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
            mail: Vec::new(),
            coordination: Coordination::default(),
            accounts: AccountsInUse::default(),
            gates: Gates::default(),
            point_marks: PointMarks::default(),
            tokens: Tokens::default(),
            work: WorkSeen::default(),
            team: TeamSeen::default(),
            requests: BTreeMap::new(),
            resumed_at: None,
        }
    }
}

impl ExecutionState {
    /// Status shown to the user, which drives the kanban column.
    ///
    /// While the execution is active (queued, running or waiting), pending human
    /// requests decide: any non-review request → `WaitingAnswer` (it blocks work in
    /// progress), otherwise a review gate → `WaitingReview`, unless it is held (see
    /// [`ExecutionState::is_held`]). Other statuses (paused, interrupted, terminal) win over
    /// pending requests.
    pub fn status(&self) -> ExecutionStatus {
        use ExecutionStatus as S;
        match self.lifecycle {
            S::Queued | S::Running | S::WaitingAnswer | S::WaitingReview => {
                let asked = self.pending.values().filter(|p| !self.is_held(p));
                let waiting = asked.map(|p| p.kind.waiting_status());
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

    /// A review that waits for an agent, not for the human: they wrote to an agent whose step
    /// is over, and it works again on what there is to review.
    pub fn is_held(&self, request: &PendingRequest) -> bool {
        use AgentRunStatus as A;
        let review = matches!(
            request.kind,
            PendingKind::Human {
                kind: HumanRequestKind::Review,
                ..
            }
        );
        let step_over = |step| self.steps.get(step).is_some_and(|s| s.ended_at.is_some());
        review
            && self.agents.values().any(|a| {
                matches!(a.status, A::Queued | A::Running | A::Asleep) && step_over(&a.step)
            })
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
        let check = self.work.awaits(agent, call_id);
        let Some(run) = self.step_runs.get_mut(step) else {
            return;
        };
        let tool = run
            .open_calls
            .iter()
            .position(|(id, _)| id == call_id)
            .map(|at| run.open_calls.remove(at).1);
        let Some(output) = failure.filter(|o| !crate::checks::command_interrupted(o)) else {
            return;
        };
        let tool = tool.unwrap_or_default();
        let signature = crate::stall::error_signature(&tool, output);
        if let Some(group) = run.errors.iter_mut().find(|g| g.signature == signature) {
            group.count += 1;
            group.check &= check;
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
            check,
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
    /// Version 14: what happens to the team. Version 15: the points worked on in another folder,
    /// and the checks without the arguments of their commands. Version 16: the files written since
    /// the last tests of an agent, their whole path, and the agents a call waits for.
    const STATE_VERSION: u32 = 18;

    fn apply(&mut self, envelope: &EventEnvelope<ExecutionEvent>) {
        let ts = envelope.ts;
        let seq = envelope.seq;
        self.updated_at = Some(ts);
        self.last_seq = seq;
        self.tokens.apply(&envelope.event);
        super::requests::fold(&mut self.requests, envelope);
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
            } => {
                self.gates.step_changed(step, *state);
                self.set_step(step, *state, reason.clone(), (seq, ts));
            }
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
                ..
            } => self.tool_result(step, agent, call_id, is_error.then_some(output), (seq, ts)),
            ExecutionEvent::AgentRegistered {
                step,
                agent,
                name,
                label,
                role,
                repo,
                parent,
                worktree,
                runs_on,
                ..
            } => {
                self.agents.insert(
                    agent.clone(),
                    AgentTrack {
                        step: step.clone(),
                        name: name.clone(),
                        label: label.clone(),
                        role: *role,
                        repo: repo.clone(),
                        parent: parent.clone(),
                        worktree: worktree.clone(),
                        harness: runs_on.harness,
                        status: AgentRunStatus::Queued,
                        progress: None,
                        earlier_plan: None,
                        pulse: AgentPulse {
                            status_since: Some(ts),
                            ..AgentPulse::default()
                        },
                    },
                );
            }
            ExecutionEvent::AgentSessionStarted { agent, harness, .. } => {
                // Its own status does not change: it only answers, or works again.
                if self.is_finished() {
                    self.resumed_at = Some(ts);
                }
                if let Some(track) = self.agents.get_mut(agent) {
                    track.harness = Some(*harness);
                }
                self.accounts.apply(&envelope.event);
            }
            ExecutionEvent::AgentStatusChanged { agent, status, .. } => {
                if let Some(track) = self.agents.get_mut(agent) {
                    let woken = track.status == AgentRunStatus::Asleep
                        && matches!(status, AgentRunStatus::Queued | AgentRunStatus::Running);
                    self.coordination.wakes += u32::from(woken);
                    track.status = *status;
                }
                if !status.is_live() {
                    self.plan_put_back(agent);
                }
            }
            ExecutionEvent::AgentProgress {
                agent,
                progress,
                label,
                ..
            } => {
                if let Some(track) = self.agents.get_mut(agent) {
                    let (chief, before) = (track.parent.is_none(), track.progress.as_ref());
                    self.work.plan_changed(agent, chief, before, progress, ts);
                    track.progress = Some(progress.clone());
                    track.earlier_plan = None;
                    if label.is_some() {
                        track.label.clone_from(label);
                    }
                }
            }
            ExecutionEvent::AgentRenamed { agent, label, .. } => self.renamed(agent, label),
            ExecutionEvent::AgentPlanReset { agent, .. } => self.plan_put_aside(agent),
            ExecutionEvent::AgentTurnCompleted { agent, .. } => self.plan_put_back(agent),
            ExecutionEvent::AgentPlanFinished { agent, .. } => self.plan_finished(agent, ts),
            ExecutionEvent::AgentReminded { agent, .. } => {
                if let Some(track) = self.agents.get_mut(agent) {
                    track.pulse.tracking.reminded();
                }
            }
            ExecutionEvent::AgentMessage { .. }
            | ExecutionEvent::AgentImages { .. }
            | ExecutionEvent::TaskUpdate(_)
            | ExecutionEvent::HarnessSessionId { .. }
            | ExecutionEvent::HumanMessage { .. }
            | ExecutionEvent::HumanMessageDelivered { .. }
            | ExecutionEvent::HumanMessageEdited { .. }
            | ExecutionEvent::HumanMessageRemoved { .. }
            | ExecutionEvent::AgentTurnStopped { .. }
            | ExecutionEvent::AgentSettingsChanged { .. }
            | ExecutionEvent::AgentContext { .. }
            | ExecutionEvent::ConversationCompacted { .. }
            | ExecutionEvent::BackgroundCommandChanged(_)
            | ExecutionEvent::AgentSignedOut { .. }
            | ExecutionEvent::AgentOutOfCredit(_)
            | ExecutionEvent::ReplySuggested(_)
            | ExecutionEvent::AgentError { .. } => {
                // Timeline only: read from the journal, not kept in the state.
            }
            ExecutionEvent::AccountSwitched(_) => {
                self.accounts.apply(&envelope.event);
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
            } => {
                self.point_marks.checkpoint(seq, repo, git_ref);
                self.checkpoints.push(CheckpointRecord {
                    step: step.clone(),
                    repo: repo.clone(),
                    git_ref: git_ref.clone(),
                    seq,
                    created_at: ts,
                });
            }
            ExecutionEvent::StatusChanged { status, reason } => {
                self.lifecycle = *status;
                self.resumed_at = None;
                self.status_reason.clone_from(reason);
                if self.is_finished() {
                    // Nobody will answer requests of a finished execution.
                    self.pending.clear();
                    self.mail_over();
                }
                if self.is_finished() || *status == ExecutionStatus::Interrupted {
                    // Its processes are gone, whatever they last said.
                    self.work.ended();
                    for track in self.agents.values_mut().filter(|a| a.status.is_live()) {
                        track.status = AgentRunStatus::Failed;
                        track.pulse.ended(ts);
                    }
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
                missing,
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
                            missing: missing.clone(),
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
            } => {
                self.point_marks.checkpoint(seq, repo, git_ref);
                self.gates
                    .restored(&self.checkpoints, step, repo, safety_ref.as_deref());
                self.restores.push(RestoreRecord {
                    step: step.clone(),
                    repo: repo.clone(),
                    git_ref: git_ref.clone(),
                    safety_ref: safety_ref.clone(),
                    seq,
                    restored_at: ts,
                });
            }
            ExecutionEvent::GateOpened(gate) => {
                self.gates.opened(gate);
                self.point_marks.whole(seq, None, &gate.repos);
            }
            ExecutionEvent::HandEdits(edits) => self.gates.edited(edits, seq),
            ExecutionEvent::GateAnswered(gate) => {
                self.gates.answered(gate, envelope.seq, ts);
                self.point_marks.whole(seq, None, &gate.repos);
            }
            ExecutionEvent::PointMarked(mark) => self.point_marks.marked(seq, mark),
            ExecutionEvent::Team(event) => self.team.apply(event, ts),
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
                self.point_marks.merged(seq, name);
            }
            ExecutionEvent::WorktreeRemoved { name } => {
                self.worktrees.retain(|w| w.name != *name);
            }
            ExecutionEvent::AgentMailSent(mail) => self.mail_sent(mail, ts),
            ExecutionEvent::AgentMailSettled { message, outcome } => {
                self.mail_settled(message, *outcome);
            }
            ExecutionEvent::AgentMailOverdue { message } => self.mail_overdue(message),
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
        self.see_work(&envelope.event, seq, ts);
        suggestion::follow(&mut self.agents, &envelope.event);
        if let Some(track) = doer(&envelope.event).and_then(|id| self.agents.get_mut(id)) {
            track.pulse.apply(&envelope.event, seq, ts);
        }
    }
}

#[cfg(test)]
mod tests;
