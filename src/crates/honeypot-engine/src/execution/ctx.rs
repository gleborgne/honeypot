//! Shared state of one running execution: journal, workspace, artifacts, live
//! agents, pending human requests, verdicts, file claims.
//!
//! Every std mutex here guards a short, synchronous critical section and is never
//! held across an `.await`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use honeypot_config::ResolvedOrchestration;
use honeypot_config::model::PermissionPolicy;
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, HarnessKind, HumanAnswer, HumanRequestKind,
    LearnScope, PermissionDecision, ProjectId, RequestId, StepId, StepState,
};
use honeypot_store::{DataLayout, TaskLayout};
use tokio::sync::{Notify, broadcast, oneshot};
use tokio::task::AbortHandle;

use crate::actions::GitHost;
use crate::artifacts::{ArtifactScope, EXECUTION_DIFF, SUMMARY_MD, WORKSTREAMS_MD};
use crate::error::EngineError;
use crate::events::EngineEvent;
use crate::journal::Journal;
use crate::mcp::McpLink;
use crate::permissions::{self, PolicyVerdict};
use crate::registry::HarnessRegistry;
use crate::scheduler::{CheckLocks, SchedulerHandle, WaitReason};
use crate::slot::AgentSlot;
use crate::sync::lock;
use crate::tools::{AgentId, AgentInfo, AgentMail, AgentStatus, Role, VerdictRecord};
use crate::workspace::{Workspace, WorkspaceMode};

use super::TaskSpec;
use super::team::{Crew, Grant, Team};
use super::worktrees::Place;

/// Engine-wide services shared by every execution.
pub(crate) struct Services {
    pub layout: DataLayout,
    pub harnesses: HarnessRegistry,
    pub scheduler: SchedulerHandle,
    pub check_locks: CheckLocks<PathBuf>,
    pub git_host: Arc<dyn GitHost>,
    pub events: broadcast::Sender<EngineEvent>,
    pub quota: QuotaBoard,
    pub executions: Mutex<HashMap<ExecutionId, Arc<ExecutionCtx>>>,
    /// The internal MCP server, when the engine runs one.
    pub mcp: Option<McpLink>,
    /// The live free chats (§9).
    pub chats: crate::chat::Chats,
    /// The host of workstreams (§8), injected by the service once it exists.
    pub workstreams: std::sync::RwLock<Option<Arc<dyn crate::workstreams::WorkstreamHost>>>,
    /// The host of the concierge's tools (§17), injected by the service.
    pub concierge: std::sync::RwLock<Option<Arc<dyn crate::concierge::ConciergeHost>>>,
}

impl Services {
    pub fn workstream_host(&self) -> Option<Arc<dyn crate::workstreams::WorkstreamHost>> {
        self.workstreams
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn concierge_host(&self) -> Option<Arc<dyn crate::concierge::ConciergeHost>> {
        self.concierge
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl Services {
    pub fn execution(&self, id: &ExecutionId) -> Option<Arc<ExecutionCtx>> {
        lock(&self.executions).get(id).cloned()
    }
}

/// Harnesses whose quota is exhausted, and a wake-up when one comes back.
#[derive(Default)]
pub(crate) struct QuotaBoard {
    paused: Mutex<HashSet<HarnessKind>>,
    notify: Notify,
}

impl QuotaBoard {
    pub fn pause(&self, kind: HarnessKind) {
        lock(&self.paused).insert(kind);
    }

    pub fn restore(&self, kind: HarnessKind) {
        lock(&self.paused).remove(&kind);
        self.notify.notify_waiters();
    }

    pub async fn wait_restored(&self, kind: HarnessKind) {
        loop {
            // Created before the check: `notify_waiters` reaches it even if not polled yet.
            let notified = self.notify.notified();
            if !lock(&self.paused).contains(&kind) {
                return;
            }
            notified.await;
        }
    }
}

/// A scope of steps: the root orchestration or a sub-orchestration.
#[derive(Debug, Clone)]
pub(crate) struct Scope {
    /// Prefix of journal step ids: `""` for the root, `"review."` for a child.
    pub prefix: String,
    pub artifacts: ArtifactScope,
    /// `max_agents` of the orchestration (and of its parents): caps the agents working
    /// at once below an agent of this scope.
    pub max_agents: Option<u32>,
}

impl Scope {
    pub fn step_id(&self, local: &str) -> StepId {
        StepId::from(format!("{}{local}", self.prefix))
    }

    /// Scope of a sub-orchestration: its own `max_agents` cannot exceed the parent's.
    pub fn child(&self, step: &str, max_agents: Option<u32>) -> Self {
        Self {
            prefix: format!("{}{step}.", self.prefix),
            artifacts: self.artifacts.child(step),
            max_agents: min_limit(self.max_agents, max_agents),
        }
    }
}

/// The tighter of two optional limits.
pub(crate) fn min_limit(a: Option<u32>, b: Option<u32>) -> Option<u32> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

enum PendingTx {
    Human(oneshot::Sender<HumanAnswer>),
    Permission(oneshot::Sender<PermissionDecision>),
}

/// A request waiting for the human.
struct Pending {
    tx: PendingTx,
    step: StepId,
    /// Agent run that asked (`ask_human`, permission), if any.
    agent: Option<AgentId>,
    prompt: String,
    /// Tool and input of a permission request.
    permission: Option<(String, serde_json::Value)>,
}

/// An `ask_human` of a parked agent: the agent process was stopped while it
/// waited; the answer is delivered here and the session resumed with it.
pub(crate) struct ParkedRequest {
    pub request: RequestId,
    pub prompt: String,
    pub answer: oneshot::Receiver<HumanAnswer>,
}

/// Key of `ExecutionCtx::learned` for the rules learned for the whole project (every agent).
/// Agent names are file-name-like and never empty, so it cannot collide.
const PROJECT_LEARNED: &str = "";

/// Permissions learned during the execution ("allow always"), per agent name.
#[derive(Default, Clone)]
struct Learned {
    policy: PermissionPolicy,
    /// Tools fitting no policy category, allowed by name.
    tools: HashSet<String>,
}

/// A new agent run ([`ExecutionCtx::register_agent`]).
pub(crate) struct NewAgent<'a> {
    pub name: &'a str,
    pub step: &'a StepId,
    pub role: Role,
    pub scope: &'a Scope,
    pub place: Place,
    pub repo: Option<String>,
    pub parent: Option<AgentId>,
    pub label: Option<String>,
    pub depth: u32,
    pub crew: Arc<Crew>,
    pub bounded_by: Option<AgentId>,
}

/// What the driver of a registered agent needs.
pub(crate) struct Registered {
    pub id: AgentId,
    pub slot: Arc<AgentSlot>,
    pub team: Arc<Team>,
    pub workdir: PathBuf,
}

pub(crate) struct AgentEntry {
    pub info: AgentInfo,
    pub slot: Arc<AgentSlot>,
    pub scope: Scope,
    pub place: Place,
    pub workdir: PathBuf,
    pub mailbox: Vec<AgentMail>,
    /// The agents it created.
    pub team: Arc<Team>,
    /// What it may create.
    pub crew: Arc<Crew>,
    /// Levels below the first agent of the step.
    pub depth: u32,
    /// The agent whose permissions cap its own.
    pub bounded_by: Option<AgentId>,
    /// What its children cannot exceed (set with `permissions`).
    pub grant: Option<Grant>,
    /// Policy of the resolved agent currently running (set at each session start,
    /// so a quota fallback brings its own policy).
    pub permissions: PermissionPolicy,
    /// Input side of the agent's harness session, while one runs (human messages).
    pub live: Option<crate::messages::LiveSession>,
}

pub(crate) struct ExecutionCtx {
    pub id: ExecutionId,
    pub project: ProjectId,
    pub task: TaskSpec,
    pub resolved: ResolvedOrchestration,
    pub services: Arc<Services>,
    pub journal: Journal,
    /// Where the steps of the run work.
    pub workspace: Arc<Workspace>,
    /// The worktrees agents asked for; `None` while one is being created.
    pub worktrees: Mutex<BTreeMap<String, Option<Arc<Workspace>>>>,
    pub root_scope: Scope,
    /// The folder of the task: this run, its worktrees and its sessions live in it.
    pub folder: TaskLayout,
    pending: Mutex<HashMap<RequestId, Pending>>,
    learned: Mutex<HashMap<String, Learned>>,
    agents: Mutex<BTreeMap<AgentId, AgentEntry>>,
    next_agent: AtomicU64,
    verdicts: Mutex<Vec<(u64, VerdictRecord)>>,
    verdict_counter: AtomicU64,
    claims: Mutex<BTreeMap<String, BTreeSet<AgentId>>>,
    loop_exits: Mutex<HashSet<StepId>>,
    feedback_target: Mutex<Option<StepId>>,
    pub scratchpad_lock: Mutex<()>,
    /// Held while the agent tree changes shape (see `team`).
    pub spawn_lock: Mutex<()>,
    pub abort: Mutex<Option<AbortHandle>>,
    /// Pause flag and running steps (human control).
    pub control: super::control::Control,
}

impl ExecutionCtx {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: ExecutionId,
        project: ProjectId,
        task: TaskSpec,
        resolved: ResolvedOrchestration,
        services: Arc<Services>,
        journal: Journal,
        workspace: Workspace,
        folder: TaskLayout,
    ) -> Self {
        let max_agents = resolved.root.max_agents;
        let artifacts_dir = folder.run_artifacts(&id);
        Self {
            id,
            project,
            task,
            resolved,
            services,
            journal,
            workspace: Arc::new(workspace),
            worktrees: Mutex::new(BTreeMap::new()),
            root_scope: Scope {
                prefix: String::new(),
                artifacts: ArtifactScope::root(artifacts_dir),
                max_agents,
            },
            folder,
            pending: Mutex::new(HashMap::new()),
            learned: Mutex::new(HashMap::new()),
            agents: Mutex::new(BTreeMap::new()),
            next_agent: AtomicU64::new(1),
            verdicts: Mutex::new(Vec::new()),
            verdict_counter: AtomicU64::new(0),
            claims: Mutex::new(BTreeMap::new()),
            loop_exits: Mutex::new(HashSet::new()),
            feedback_target: Mutex::new(None),
            scratchpad_lock: Mutex::new(()),
            spawn_lock: Mutex::new(()),
            abort: Mutex::new(None),
            control: super::control::Control::default(),
        }
    }

    /// Status of a running execution that is not waiting on a quota: `Paused` while
    /// the human holds it, `Running` otherwise.
    pub fn active_status(&self) -> ExecutionStatus {
        if self.control.is_paused() {
            ExecutionStatus::Paused
        } else {
            ExecutionStatus::Running
        }
    }

    /// Nothing new starts while the human holds the execution.
    pub async fn wait_resumed(&self) {
        self.control.wait_resumed().await;
    }

    pub fn append(&self, event: ExecutionEvent) -> Result<(), EngineError> {
        self.journal.append(event).map(|_| ())
    }

    pub fn set_step(
        &self,
        step: &StepId,
        state: StepState,
        reason: Option<String>,
    ) -> Result<(), EngineError> {
        self.append(ExecutionEvent::StepStateChanged {
            step: step.clone(),
            state,
            reason,
        })
    }

    pub fn set_status(
        &self,
        status: ExecutionStatus,
        reason: Option<String>,
    ) -> Result<(), EngineError> {
        self.append(ExecutionEvent::StatusChanged { status, reason })
    }

    pub fn emit(&self, event: EngineEvent) {
        let _ = self.services.events.send(event);
    }

    // -----------------------------------------------------------------------
    // Human requests
    // -----------------------------------------------------------------------

    /// Journals a `HumanRequested` and waits for the answer. With `slot`, the
    /// calling agent gives its scheduler slot back meanwhile.
    pub async fn ask_human(
        &self,
        step: &StepId,
        kind: HumanRequestKind,
        prompt: String,
        slot: Option<&AgentSlot>,
    ) -> Result<HumanAnswer, EngineError> {
        self.ask_human_as(step, None, kind, prompt, slot).await
    }

    /// [`Self::ask_human`] on behalf of the agent run `agent`: such a request can
    /// be parked while the agent is stopped ([`Self::park_human_requests`]).
    pub async fn ask_human_as(
        &self,
        step: &StepId,
        agent: Option<&AgentId>,
        kind: HumanRequestKind,
        prompt: String,
        slot: Option<&AgentSlot>,
    ) -> Result<HumanAnswer, EngineError> {
        let request = RequestId::new();
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(
            request.clone(),
            Pending {
                tx: PendingTx::Human(tx),
                step: step.clone(),
                agent: agent.cloned(),
                prompt: prompt.clone(),
                permission: None,
            },
        );
        if let Err(e) = self.append(ExecutionEvent::HumanRequested {
            request: request.clone(),
            step: step.clone(),
            kind,
            prompt,
        }) {
            lock(&self.pending).remove(&request);
            return Err(e);
        }
        let answer = match slot {
            Some(slot) => slot.wait(WaitReason::Human, rx).await,
            None => rx.await,
        };
        answer.map_err(|_| EngineError::Invalid(format!("request {request} was dropped")))
    }

    /// Judges a permission request against the policy of the agent run `agent`
    /// and what it learned during this execution. Deny wins. An agent created by another
    /// one never gets more than its parent: the strictest policy of the chain counts.
    pub fn policy_verdict(
        &self,
        agent: &AgentId,
        tool: &str,
        input: &serde_json::Value,
    ) -> PolicyVerdict {
        let Some((name, policy)) =
            self.with_agent(agent, |e| (e.info.name.clone(), e.permissions.clone()))
        else {
            return PolicyVerdict::Ask;
        };
        let (workspace, artifacts) = self.dirs_of(agent).unwrap_or_default();
        let dirs = permissions::Dirs {
            workspace: &workspace,
            artifacts: &artifacts,
        };
        let verdicts: Vec<PolicyVerdict> = std::iter::once(policy)
            .chain(self.bounding_policies(agent))
            .map(|policy| permissions::evaluate(&policy, tool, input, &dirs))
            .collect();
        if verdicts.contains(&PolicyVerdict::Deny) {
            return PolicyVerdict::Deny;
        }
        if !verdicts.contains(&PolicyVerdict::Ask) {
            return PolicyVerdict::Allow;
        }
        let learned = {
            let all = lock(&self.learned);
            let mut learned = all.get(&name).cloned().unwrap_or_default();
            if let Some(project) = all.get(PROJECT_LEARNED) {
                learned.policy = learned.policy.with_learned(&project.policy);
                learned.tools.extend(project.tools.iter().cloned());
            }
            learned
        };
        let by_name =
            learned.tools.contains(tool) && permissions::categorize(tool, input).is_empty();
        if by_name || permissions::allowed_by(&learned.policy, tool, input, &dirs) {
            PolicyVerdict::Allow
        } else {
            PolicyVerdict::Ask
        }
    }

    /// The policies of the agents that cap `agent`, nearest first.
    fn bounding_policies(&self, agent: &AgentId) -> Vec<PermissionPolicy> {
        let agents = lock(&self.agents);
        let mut out = Vec::new();
        let mut current = agents.get(agent).and_then(|e| e.bounded_by.as_ref());
        while let Some(entry) = current.and_then(|id| agents.get(id)) {
            out.push(entry.permissions.clone());
            current = entry.bounded_by.as_ref();
        }
        out
    }

    /// Decides a permission request: by policy when it covers the request
    /// (not journaled, only traced), otherwise journals a `PermissionRequested`
    /// and waits for the human (slot given back).
    pub async fn ask_permission(
        &self,
        step: &StepId,
        agent: &str,
        tool: &str,
        input: serde_json::Value,
        slot: Option<&AgentSlot>,
    ) -> Result<PermissionDecision, EngineError> {
        let agent_id = AgentId::from(agent);
        match self.policy_verdict(&agent_id, tool, &input) {
            PolicyVerdict::Allow => {
                tracing::debug!(%agent, tool, "permission allowed by policy");
                return Ok(PermissionDecision::AllowOnce);
            }
            PolicyVerdict::Deny => {
                tracing::debug!(%agent, tool, "permission denied by policy");
                return Ok(PermissionDecision::Deny);
            }
            PolicyVerdict::Ask => {}
        }
        let request = RequestId::new();
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(
            request.clone(),
            Pending {
                tx: PendingTx::Permission(tx),
                step: step.clone(),
                agent: Some(agent_id),
                prompt: format!("{tool}: {input}"),
                permission: Some((tool.to_owned(), input.clone())),
            },
        );
        if let Err(e) = self.append(ExecutionEvent::PermissionRequested {
            request: request.clone(),
            step: step.clone(),
            agent: agent.to_owned(),
            tool: tool.to_owned(),
            input,
        }) {
            lock(&self.pending).remove(&request);
            return Err(e);
        }
        let decision = match slot {
            Some(slot) => slot.wait(WaitReason::Permission, rx).await,
            None => rx.await,
        };
        decision.map_err(|_| EngineError::Invalid(format!("request {request} was dropped")))
    }

    pub fn answer_human(
        &self,
        request: &RequestId,
        answer: HumanAnswer,
    ) -> Result<(), EngineError> {
        let mut pending = lock(&self.pending);
        match pending.get(request).map(|p| &p.tx) {
            None => return Err(EngineError::UnknownRequest(request.clone())),
            Some(PendingTx::Permission(_)) => {
                return Err(EngineError::WrongAnswerKind(request.clone()));
            }
            Some(PendingTx::Human(_)) => {}
        }
        // Journal first: the answer is durable before anything reacts to it.
        self.append(ExecutionEvent::HumanAnswered {
            request: request.clone(),
            answer: answer.clone(),
        })?;
        if let Some(Pending {
            tx: PendingTx::Human(tx),
            ..
        }) = pending.remove(request)
        {
            let _ = tx.send(answer);
        }
        Ok(())
    }

    pub fn answer_permission(
        &self,
        request: &RequestId,
        decision: PermissionDecision,
    ) -> Result<(), EngineError> {
        let mut pending = lock(&self.pending);
        match pending.get(request).map(|p| &p.tx) {
            None => return Err(EngineError::UnknownRequest(request.clone())),
            Some(PendingTx::Human(_)) => {
                return Err(EngineError::WrongAnswerKind(request.clone()));
            }
            Some(PendingTx::Permission(_)) => {}
        }
        self.append(ExecutionEvent::PermissionAnswered {
            request: request.clone(),
            decision,
        })?;
        let Some(entry) = pending.remove(request) else {
            return Ok(());
        };
        drop(pending);
        if let Some(scope) = decision.learn_scope()
            && let (Some(agent), Some((tool, input))) = (&entry.agent, &entry.permission)
        {
            self.learn(&entry.step, agent, tool, input, scope);
        }
        if let PendingTx::Permission(tx) = entry.tx {
            let _ = tx.send(decision);
        }
        Ok(())
    }

    /// "Allow always": the agent (by name), or every agent of the execution for the
    /// project scope, keeps the rule for the rest of the execution, and
    /// [`EngineEvent::PermissionLearned`] lets the service persist it.
    fn learn(
        &self,
        step: &StepId,
        agent: &AgentId,
        tool: &str,
        input: &serde_json::Value,
        scope: LearnScope,
    ) {
        let Some(name) = self.with_agent(agent, |e| e.info.name.clone()) else {
            return;
        };
        let rule = permissions::learned_rules(tool, input)
            .into_iter()
            .fold(PermissionPolicy::default(), |policy, (category, rule)| {
                policy.with_learned(&category.policy_with(rule))
            });
        {
            let mut learned = lock(&self.learned);
            let key = match scope {
                LearnScope::Agent => name.clone(),
                LearnScope::Project => PROJECT_LEARNED.to_owned(),
            };
            let entry = learned.entry(key).or_default();
            entry.policy = entry.policy.with_learned(&rule);
            if rule.is_empty() {
                entry.tools.insert(tool.to_owned());
            }
        }
        self.emit(EngineEvent::PermissionLearned {
            execution: self.id.clone(),
            step: step.clone(),
            agent: name,
            tool: tool.to_owned(),
            rule,
            scope,
        });
    }

    /// Removes the pending requests `of` accepts, given their step and the agent that
    /// asked (nobody will answer them any more) and returns their ids. Their waiters see the request dropped.
    pub fn withdraw_requests(
        &self,
        of: impl Fn(&StepId, Option<&AgentId>) -> bool,
    ) -> Vec<RequestId> {
        let mut pending = lock(&self.pending);
        let ids: Vec<RequestId> = pending
            .iter()
            .filter(|(_, p)| of(&p.step, p.agent.as_ref()))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            pending.remove(id);
        }
        ids
    }

    /// True when the agent run `agent` waits on an `ask_human` of its own.
    pub fn has_human_requests(&self, agent: &AgentId) -> bool {
        lock(&self.pending)
            .values()
            .any(|p| p.agent.as_ref() == Some(agent) && matches!(p.tx, PendingTx::Human(_)))
    }

    /// Parks the `ask_human` requests of `agent` before its process is stopped:
    /// their answers now go to the returned [`ParkedRequest`]s. The previous
    /// senders are returned too: keep them alive until the process is stopped, so
    /// the agent never sees its pending call fail.
    pub fn park_human_requests(
        &self,
        agent: &AgentId,
    ) -> (Vec<ParkedRequest>, Vec<oneshot::Sender<HumanAnswer>>) {
        let mut parked = Vec::new();
        let mut previous = Vec::new();
        for (request, p) in lock(&self.pending).iter_mut() {
            if p.agent.as_ref() != Some(agent) || !matches!(p.tx, PendingTx::Human(_)) {
                continue;
            }
            let (tx, rx) = oneshot::channel();
            if let PendingTx::Human(old) = std::mem::replace(&mut p.tx, PendingTx::Human(tx)) {
                previous.push(old);
            }
            parked.push(ParkedRequest {
                request: request.clone(),
                prompt: p.prompt.clone(),
                answer: rx,
            });
        }
        (parked, previous)
    }

    // -----------------------------------------------------------------------
    // Checkpoints and artifacts
    // -----------------------------------------------------------------------

    pub fn checkpoint(&self, step: &StepId) -> Result<(), EngineError> {
        for r in self.workspace.checkpoint(self.id.as_str(), step.as_str())? {
            self.append(ExecutionEvent::Checkpoint {
                step: step.clone(),
                repo: r.repo,
                git_ref: r.git_ref,
            })?;
        }
        Ok(())
    }

    /// Puts the code back to the checkpoint taken before `step` (where one exists).
    pub fn restore(&self, step: &StepId) -> Result<(), EngineError> {
        for (r, safety) in self.workspace.restore(self.id.as_str(), step.as_str())? {
            self.append(ExecutionEvent::CheckpointRestored {
                step: step.clone(),
                repo: r.repo,
                git_ref: r.git_ref,
                safety_ref: Some(safety),
            })?;
        }
        Ok(())
    }

    /// A rollback would also erase the work of other executions running on the
    /// same current branch (§8): it is refused then.
    pub fn rollback_blocked(&self) -> bool {
        if self.workspace.mode() != WorkspaceMode::CurrentBranch {
            return false;
        }
        let mine: BTreeSet<PathBuf> = self
            .workspace
            .repos()
            .iter()
            .map(|r| r.source.clone())
            .collect();
        let others: Vec<Arc<ExecutionCtx>> = lock(&self.services.executions)
            .values()
            .filter(|c| c.id != self.id)
            .cloned()
            .collect();
        others.iter().any(|other| {
            other.workspace.mode() == WorkspaceMode::CurrentBranch
                && other
                    .workspace
                    .repos()
                    .iter()
                    .any(|r| mine.contains(&r.source))
        })
    }

    /// Computes `execution.diff`: current code against the first checkpoint of the execution.
    pub fn execution_diff(&self) -> Result<String, EngineError> {
        let bases: BTreeMap<String, String> = self.journal.with_state(|state| {
            let mut bases = BTreeMap::new();
            for c in &state.checkpoints {
                bases
                    .entry(c.repo.clone())
                    .or_insert_with(|| c.git_ref.clone());
            }
            bases
        });
        self.workspace.diff(&bases)
    }

    /// Writes the virtual artifacts among `names` that are computed on demand.
    ///
    /// `workstreams.md` is generated from the state of the task's workstreams; the root
    /// `summary.md` gets the same report as a marked section (§8, rule 11).
    pub async fn materialize<'a>(
        &self,
        scope: &Scope,
        names: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), EngineError> {
        let names: Vec<&str> = names.into_iter().collect();
        // Images uploaded to the task since the launch are copied next to `task.md`.
        crate::artifacts::sync_task_attachments(
            &self.folder.files(),
            &self.root_scope.artifacts,
            &self.task,
        )?;
        for name in names {
            if name == EXECUTION_DIFF {
                let diff = self.execution_diff()?;
                scope.artifacts.write(EXECUTION_DIFF, diff.as_bytes())?;
            } else if name == WORKSTREAMS_MD {
                let report = self.workstreams_report().await;
                let text = if report.is_empty() {
                    honeypot_i18n::translate("engine.workstreams.none", &[])
                } else {
                    report
                };
                scope.artifacts.write(WORKSTREAMS_MD, text.as_bytes())?;
            } else if name == SUMMARY_MD && scope.artifacts == self.root_scope.artifacts {
                self.refresh_summary(false).await?;
            }
        }
        Ok(())
    }

    /// The report of the workstreams of this task; empty when it has none (or is itself
    /// a workstream, or the engine has no host).
    pub async fn workstreams_report(&self) -> String {
        if self.task.parent.is_some() {
            return String::new();
        }
        let Some(host) = self.services.workstream_host() else {
            return String::new();
        };
        let parent = crate::workstreams::ParentRef {
            project: self.project.clone(),
            task: self.task.id.clone(),
            execution: self.id.clone(),
            agent: "engine".to_owned(),
        };
        match host.status(&parent, None).await {
            Ok(list) => crate::workstreams::render_report(&self.task.title, &list),
            Err(e) => {
                tracing::warn!(execution = %self.id, error = %e, "cannot read the workstreams");
                String::new()
            }
        }
    }

    /// Keeps the workstreams section of the root `summary.md` up to date (written by the
    /// engine, so deterministic). `create` also writes `summary.md` when no agent did
    /// (end of the run).
    pub async fn refresh_summary(&self, create: bool) -> Result<(), EngineError> {
        let artifacts = &self.root_scope.artifacts;
        let exists = artifacts.exists(SUMMARY_MD);
        if !exists && !create {
            return Ok(());
        }
        let section = self.workstreams_report().await;
        if section.is_empty() && !exists {
            return Ok(());
        }
        let current = if exists {
            artifacts.read_to_string(SUMMARY_MD)?
        } else {
            String::new()
        };
        if section.is_empty() && !current.contains(crate::workstreams::REPORT_BEGIN) {
            return Ok(());
        }
        let updated = crate::workstreams::with_report_section(&current, &section);
        if updated != current {
            artifacts.write(SUMMARY_MD, updated.as_bytes())?;
        }
        Ok(())
    }

    /// Writes an artifact of `scope` and journals it as written by `step`.
    pub fn put_artifact(
        &self,
        scope: &Scope,
        step: &StepId,
        name: &str,
        content: &[u8],
    ) -> Result<PathBuf, EngineError> {
        let path = scope.artifacts.write(name, content)?;
        self.append(ExecutionEvent::ArtifactWritten {
            step: step.clone(),
            name: scope.artifacts.journal_name(name),
        })?;
        Ok(path)
    }

    pub fn set_feedback_target(&self, step: StepId) {
        *lock(&self.feedback_target) = Some(step);
    }

    /// True (once) when `step` is the target of the last rejected `human_gate`.
    pub fn take_feedback_target(&self, step: &StepId) -> bool {
        let mut target = lock(&self.feedback_target);
        if target.as_ref() == Some(step) {
            *target = None;
            true
        } else {
            false
        }
    }

    // -----------------------------------------------------------------------
    // Agents
    // -----------------------------------------------------------------------

    pub fn register_agent(&self, new: NewAgent<'_>) -> Result<Registered, EngineError> {
        let NewAgent {
            name,
            step,
            role,
            scope,
            place,
            repo,
            parent,
            label,
            depth,
            crew,
            bounded_by,
        } = new;
        let workdir = place.workspace.dir_for(repo.as_deref())?;
        let n = self.next_agent.fetch_add(1, Ordering::SeqCst);
        let id = AgentId::from(format!("{name}-{n}"));
        let slot = Arc::new(AgentSlot::new());
        let team = Arc::new(Team::default());
        // Journaled so the lanes of an ended execution can be rebuilt (`projection::lanes`).
        self.append(ExecutionEvent::AgentRegistered {
            step: step.clone(),
            agent: id.to_string(),
            name: name.to_owned(),
            role,
            repo: repo.clone(),
            parent: parent.as_ref().map(ToString::to_string),
            label: label.clone(),
            worktree: place.worktree.clone(),
        })?;
        lock(&self.agents).insert(
            id.clone(),
            AgentEntry {
                info: AgentInfo {
                    id: id.clone(),
                    name: name.to_owned(),
                    step: step.clone(),
                    role,
                    status: AgentStatus::Queued,
                    repo,
                    parent,
                    label,
                    worktree: place.worktree.clone(),
                },
                slot: Arc::clone(&slot),
                scope: scope.clone(),
                place,
                workdir: workdir.clone(),
                mailbox: Vec::new(),
                team: Arc::clone(&team),
                crew,
                depth,
                bounded_by,
                grant: None,
                permissions: PermissionPolicy::default(),
                live: None,
            },
        );
        Ok(Registered {
            id,
            slot,
            team,
            workdir,
        })
    }

    /// A resumed execution numbers its new agent runs after the ones its journal holds,
    /// so their ids (`dev-3`) never collide.
    pub fn skip_agent_ids(&self, used: u64) {
        self.next_agent.fetch_max(used + 1, Ordering::SeqCst);
    }

    pub fn set_agent_status(&self, id: &AgentId, status: AgentStatus) {
        let changed = {
            let mut agents = lock(&self.agents);
            match agents.get_mut(id) {
                Some(entry) if entry.info.status != status => {
                    entry.info.status = status;
                    Some(entry.info.step.clone())
                }
                _ => None,
            }
        };
        if let Some(step) = changed
            && let Err(e) = self.append(ExecutionEvent::AgentStatusChanged {
                step,
                agent: id.to_string(),
                status,
            })
        {
            tracing::warn!(agent = %id, error = %e, "journaling the agent status");
        }
    }

    pub fn with_agent<R>(&self, id: &AgentId, f: impl FnOnce(&mut AgentEntry) -> R) -> Option<R> {
        lock(&self.agents).get_mut(id).map(f)
    }

    /// Definition name (`dev`) of the agent that asked the pending request `request`.
    pub fn pending_agent_name(&self, request: &RequestId) -> Option<String> {
        let agent = lock(&self.pending).get(request)?.agent.clone()?;
        lock(&self.agents).get(&agent).map(|e| e.info.name.clone())
    }

    pub fn agents(&self) -> Vec<AgentInfo> {
        lock(&self.agents)
            .values()
            .map(|e| e.info.clone())
            .collect()
    }

    /// Unfinished agents of the steps `of` accepts, with their slot and their own agents.
    pub fn live_agents(
        &self,
        of: impl Fn(&StepId) -> bool,
    ) -> Vec<(AgentId, Arc<AgentSlot>, Arc<Team>)> {
        lock(&self.agents)
            .values()
            .filter(|e| of(&e.info.step) && e.info.status.is_live())
            .map(|e| (e.info.id.clone(), Arc::clone(&e.slot), Arc::clone(&e.team)))
            .collect()
    }

    /// Stops what still runs (cancellation): sub-agent tasks are aborted, every
    /// scheduler slot goes back, unfinished agents are marked failed.
    pub async fn shutdown_agents(&self) {
        let entries: Vec<(AgentId, Arc<AgentSlot>)> = {
            let _guard = lock(&self.spawn_lock);
            lock(&self.agents)
                .values()
                .map(|e| {
                    e.team.shut_down();
                    (e.info.id.clone(), Arc::clone(&e.slot))
                })
                .collect()
        };
        for (id, slot) in entries {
            slot.release().await;
            if let Some(entry) = lock(&self.agents).get_mut(&id)
                && entry.info.status.is_live()
            {
                entry.info.status = AgentStatus::Failed;
            }
        }
    }

    /// Delivers a message to every live agent whose id or name is `to`.
    /// Returns the recipients.
    pub fn deliver(&self, from: &AgentInfo, to: &str, text: &str) -> Vec<AgentId> {
        let mut agents = lock(&self.agents);
        let mut recipients = Vec::new();
        for entry in agents.values_mut() {
            let matches = entry.info.id.as_str() == to || entry.info.name == to;
            if matches && entry.info.status.is_live() && entry.info.id != from.id {
                entry.mailbox.push(AgentMail {
                    from: from.id.clone(),
                    from_name: from.name.clone(),
                    text: text.to_owned(),
                });
                entry.team.wake.notify_one();
                recipients.push(entry.info.id.clone());
            }
        }
        recipients
    }

    /// Delivers a message from outside the execution (a workstream's parent or child,
    /// the host) to every live agent named `to` (every live agent when `None`) whose
    /// role `role` accepts. Returns the recipients.
    pub fn deliver_external(
        &self,
        to: Option<&str>,
        role: impl Fn(Role) -> bool,
        from: &str,
        text: &str,
    ) -> Vec<AgentId> {
        let mut agents = lock(&self.agents);
        let mut recipients = Vec::new();
        for entry in agents.values_mut() {
            let matches = to.is_none_or(|to| entry.info.name == to) && role(entry.info.role);
            let live = matches!(
                entry.info.status,
                AgentStatus::Queued | AgentStatus::Running
            );
            if matches && live {
                entry.mailbox.push(AgentMail {
                    from: AgentId::from(from),
                    from_name: from.to_owned(),
                    text: text.to_owned(),
                });
                entry.team.wake.notify_one();
                recipients.push(entry.info.id.clone());
            }
        }
        recipients
    }

    // -----------------------------------------------------------------------
    // Verdicts, loop exits, claims
    // -----------------------------------------------------------------------

    /// Current position in the verdict history (verdicts recorded later are newer).
    pub fn verdict_mark(&self) -> u64 {
        self.verdict_counter.load(Ordering::SeqCst)
    }

    pub fn record_verdict(&self, record: VerdictRecord) {
        let n = self.verdict_counter.fetch_add(1, Ordering::SeqCst) + 1;
        lock(&self.verdicts).push((n, record));
    }

    /// Latest verdict newer than `since` from an agent or a step called `from`.
    pub fn latest_verdict(&self, from: &str, since: u64) -> Option<VerdictRecord> {
        lock(&self.verdicts)
            .iter()
            .rev()
            .take_while(|(n, _)| *n > since)
            .find(|(_, v)| v.agent == from || v.step_local == from)
            .map(|(_, v)| v.clone())
    }

    pub fn request_loop_exit(&self, step: StepId) {
        lock(&self.loop_exits).insert(step);
    }

    pub fn clear_loop_exit(&self, step: &StepId) {
        lock(&self.loop_exits).remove(step);
    }

    pub fn loop_exit_requested(&self, step: &StepId) -> bool {
        lock(&self.loop_exits).contains(step)
    }

    /// The same path in two worktrees is two files.
    fn claim_key(&self, path: &str, agent: &AgentId) -> String {
        match self.with_agent(agent, |e| e.place.worktree.clone()) {
            Some(Some(worktree)) => format!("{worktree}:{path}"),
            _ => path.to_owned(),
        }
    }

    /// Records a claim and returns the other agents claiming the same file.
    pub fn claim(&self, path: &str, agent: &AgentId) -> Vec<AgentId> {
        let key = self.claim_key(path, agent);
        let mut claims = lock(&self.claims);
        let set = claims.entry(key).or_default();
        set.insert(agent.clone());
        set.iter().filter(|a| *a != agent).cloned().collect()
    }

    pub fn release_claim(&self, path: &str, agent: &AgentId) {
        let key = self.claim_key(path, agent);
        let mut claims = lock(&self.claims);
        if let Some(set) = claims.get_mut(&key) {
            set.remove(agent);
            if set.is_empty() {
                claims.remove(&key);
            }
        }
    }

    pub fn release_all_claims(&self, agent: &AgentId) {
        let mut claims = lock(&self.claims);
        claims.retain(|_, set| {
            set.remove(agent);
            !set.is_empty()
        });
    }

    /// File claims, by path.
    pub fn claims(&self) -> BTreeMap<String, Vec<AgentId>> {
        lock(&self.claims)
            .iter()
            .map(|(p, s)| (p.clone(), s.iter().cloned().collect()))
            .collect()
    }

    pub fn scratchpad_path(&self, project: bool) -> PathBuf {
        if project {
            self.services
                .layout
                .project_dir(&self.project)
                .join("scratchpad.md")
        } else {
            self.folder.run_dir(&self.id).join("scratchpad.md")
        }
    }
}
