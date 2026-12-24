//! Pure scheduler state machine: no clock, no I/O, no async.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::time::{Duration, Instant};

use honeypot_core::{ExecutionId, HarnessKind, ProjectId, StepId, TaskId};

/// A shared quota: one harness, optionally one account of that harness.
///
/// Limits are looked up by exact key: `claude` and `claude/work` are two
/// independent quotas.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct QuotaKey {
    pub harness: HarnessKind,
    pub account: Option<String>,
}

impl QuotaKey {
    /// The default account of a harness.
    pub fn harness(harness: HarnessKind) -> Self {
        Self {
            harness,
            account: None,
        }
    }

    /// A named account of a harness.
    pub fn account(harness: HarnessKind, account: impl Into<String>) -> Self {
        Self {
            harness,
            account: Some(account.into()),
        }
    }
}

/// The default account of a harness.
impl From<HarnessKind> for QuotaKey {
    fn from(harness: HarnessKind) -> Self {
        Self::harness(harness)
    }
}

impl fmt::Display for QuotaKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.account {
            Some(account) => write!(f, "{}/{account}", self.harness),
            None => write!(f, "{}", self.harness),
        }
    }
}

/// Identifier of one agent run in the scheduler. It stays the same across
/// yields and resumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AgentRunId(u64);

impl AgentRunId {
    pub fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for AgentRunId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "run-{}", self.0)
    }
}

/// What an agent run asks for. The optional ids are only carried for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRequest {
    pub project: ProjectId,
    pub quota: QuotaKey,
    /// Higher goes first within the project.
    pub priority: i32,
    pub execution: Option<ExecutionId>,
    pub task: Option<TaskId>,
    pub step: Option<StepId>,
    /// Lowest priority (the concierge, spec §17): granted only when no other queued
    /// request waits for a slot it would take.
    pub background: bool,
}

impl AgentRequest {
    pub fn new(project: impl Into<ProjectId>, quota: QuotaKey) -> Self {
        Self {
            project: project.into(),
            quota,
            priority: 0,
            execution: None,
            task: None,
            step: None,
            background: false,
        }
    }

    /// Marks the request as background work (see [`AgentRequest::background`]).
    pub fn with_background(mut self) -> Self {
        self.background = true;
        self
    }

    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    pub fn with_execution(mut self, execution: ExecutionId) -> Self {
        self.execution = Some(execution);
        self
    }

    pub fn with_task(mut self, task: TaskId) -> Self {
        self.task = Some(task);
        self
    }

    pub fn with_step(mut self, step: StepId) -> Self {
        self.step = Some(step);
        self
    }
}

/// All limits. Replaced as a whole on config reload ([`Scheduler::set_limits`]).
/// `None` / missing entry means "no limit".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SchedulerLimits {
    /// Total number of working agents (RAM / CPU).
    pub total: Option<usize>,
    /// Per harness/account limit.
    pub per_quota: HashMap<QuotaKey, usize>,
    /// Limit for projects without their own entry in `per_project`.
    pub default_per_project: Option<usize>,
    pub per_project: HashMap<ProjectId, usize>,
    /// Agents of one task working at once; the others wait their turn.
    pub per_task: Option<usize>,
    /// Delay after which a human wait is reported by [`Scheduler::long_waits`].
    pub long_wait_after: Option<Duration>,
}

impl SchedulerLimits {
    pub fn with_total(mut self, total: usize) -> Self {
        self.total = Some(total);
        self
    }

    pub fn with_quota(mut self, quota: QuotaKey, limit: usize) -> Self {
        self.per_quota.insert(quota, limit);
        self
    }

    pub fn with_default_per_project(mut self, limit: usize) -> Self {
        self.default_per_project = Some(limit);
        self
    }

    pub fn with_project(mut self, project: impl Into<ProjectId>, limit: usize) -> Self {
        self.per_project.insert(project.into(), limit);
        self
    }

    pub fn with_per_task(mut self, limit: usize) -> Self {
        self.per_task = Some(limit);
        self
    }

    pub fn with_long_wait_after(mut self, delay: Duration) -> Self {
        self.long_wait_after = Some(delay);
        self
    }

    pub fn project_limit(&self, project: &ProjectId) -> Option<usize> {
        self.per_project
            .get(project)
            .copied()
            .or(self.default_per_project)
    }

    pub fn quota_limit(&self, quota: &QuotaKey) -> Option<usize> {
        self.per_quota.get(quota).copied()
    }
}

/// Why a working agent gave its slot back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaitReason {
    /// Agent in `wait_agent`, waiting for the answer of another agent, or asleep until the agents and the runs it started finish.
    SubAgents,
    /// Agent in `ask_human`.
    Human,
    /// Agent waiting for a permission decision.
    Permission,
}

impl WaitReason {
    /// Waits on a human: subject to the long-wait delay.
    pub fn is_human(self) -> bool {
        matches!(self, Self::Human | Self::Permission)
    }
}

/// Why a queued request is not running yet (first blocking rule, in this order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueReason {
    /// The harness/account quota is exhausted (paused).
    QuotaPaused,
    /// The task already has its maximum of working agents.
    TaskLimit {
        limit: usize,
    },
    ProjectLimit {
        limit: usize,
    },
    HarnessLimit {
        limit: usize,
    },
    TotalLimit {
        limit: usize,
    },
    /// Nothing blocks it: it will be granted by the next `schedule` call.
    Ready,
}

/// Public view of a run's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentState {
    Queued { since: Instant, resumed: bool },
    Running { since: Instant },
    Yielded { since: Instant, reason: WaitReason },
}

/// A queued request with the reason it waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedAgent {
    pub id: AgentRunId,
    pub request: AgentRequest,
    pub since: Instant,
    /// Resuming after a wait: goes before fresh requests.
    pub resumed: bool,
    pub reason: QueueReason,
}

/// How much of one harness/account quota is used ([`Scheduler::quota_usage`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaUsage {
    pub quota: QuotaKey,
    /// Agents working now (they hold a slot).
    pub running: usize,
    /// Agents waiting on a human or a sub-agent (their slot is given back).
    pub waiting: usize,
    /// Agents waiting for a slot.
    pub queued: usize,
    /// `None` = no limit.
    pub limit: Option<usize>,
    /// The quota is exhausted: nothing starts until it comes back.
    pub paused: bool,
}

/// A yielded agent waiting on a human for longer than the configured delay.
/// The engine may stop its process to free RAM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LongWait {
    pub id: AgentRunId,
    pub project: ProjectId,
    pub reason: WaitReason,
    pub since: Instant,
    pub waited: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SchedulerError {
    #[error("unknown agent run {0}")]
    UnknownRun(AgentRunId),
    #[error("agent run {0} is not running")]
    NotRunning(AgentRunId),
    #[error("agent run {0} is not yielded")]
    NotYielded(AgentRunId),
}

#[derive(Debug, Clone)]
enum RunState {
    Queued {
        since: Instant,
        /// Queue order; reassigned on resume.
        seq: u64,
        resumed: bool,
    },
    Running {
        since: Instant,
    },
    Yielded {
        since: Instant,
        reason: WaitReason,
    },
}

#[derive(Debug, Clone)]
struct Run {
    request: AgentRequest,
    state: RunState,
}

/// Running counts, computed from the runs.
#[derive(Debug, Default)]
struct Usage {
    total: usize,
    by_quota: HashMap<QuotaKey, usize>,
    by_project: HashMap<ProjectId, usize>,
    by_task: HashMap<TaskId, usize>,
}

impl Usage {
    fn add(&mut self, request: &AgentRequest) {
        self.total += 1;
        *self.by_quota.entry(request.quota.clone()).or_default() += 1;
        *self.by_project.entry(request.project.clone()).or_default() += 1;
        if let Some(task) = &request.task {
            *self.by_task.entry(task.clone()).or_default() += 1;
        }
    }

    /// First rule that blocks `request`, or `None` if both levels agree.
    fn blocker(
        &self,
        request: &AgentRequest,
        limits: &SchedulerLimits,
        paused: &HashSet<QuotaKey>,
    ) -> Option<QueueReason> {
        if paused.contains(&request.quota) {
            return Some(QueueReason::QuotaPaused);
        }
        if let (Some(limit), Some(task)) = (limits.per_task, &request.task)
            && self.by_task.get(task).copied().unwrap_or(0) >= limit
        {
            return Some(QueueReason::TaskLimit { limit });
        }
        if let Some(limit) = limits.project_limit(&request.project) {
            let used = self.by_project.get(&request.project).copied().unwrap_or(0);
            if used >= limit {
                return Some(QueueReason::ProjectLimit { limit });
            }
        }
        if let Some(limit) = limits.quota_limit(&request.quota) {
            let used = self.by_quota.get(&request.quota).copied().unwrap_or(0);
            if used >= limit {
                return Some(QueueReason::HarnessLimit { limit });
            }
        }
        if let Some(limit) = limits.total
            && self.total >= limit
        {
            return Some(QueueReason::TotalLimit { limit });
        }
        None
    }
}

/// The two-level scheduler. Deterministic: same calls, same grants.
///
/// Mutating calls never grant by themselves; call [`Scheduler::schedule`]
/// afterwards to hand out the free slots.
#[derive(Debug, Default)]
pub struct Scheduler {
    limits: SchedulerLimits,
    paused: HashSet<QuotaKey>,
    runs: BTreeMap<AgentRunId, Run>,
    next_id: u64,
    next_seq: u64,
    /// Round-robin cursor: last project that got a fresh grant.
    last_served: Option<ProjectId>,
}

impl Scheduler {
    pub fn new(limits: SchedulerLimits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    pub fn limits(&self) -> &SchedulerLimits {
        &self.limits
    }

    /// Replaces all limits (config reload). Running agents are never preempted.
    pub fn set_limits(&mut self, limits: SchedulerLimits) {
        self.limits = limits;
    }

    /// Marks a quota as exhausted: no new grant on it until restored.
    /// Returns `false` if it was already paused.
    pub fn pause_quota(&mut self, quota: QuotaKey) -> bool {
        self.paused.insert(quota)
    }

    /// Returns `false` if it was not paused.
    pub fn restore_quota(&mut self, quota: &QuotaKey) -> bool {
        self.paused.remove(quota)
    }

    pub fn is_paused(&self, quota: &QuotaKey) -> bool {
        self.paused.contains(quota)
    }

    /// The agents of `execution` that wait in the middle of their turn no longer count on
    /// `from`: they would not come back while it is paused. Those that work leave it with their
    /// session.
    pub fn move_quota(&mut self, execution: &ExecutionId, from: &QuotaKey, to: &QuotaKey) {
        for run in self.runs.values_mut() {
            let waits = matches!(
                run.state,
                RunState::Yielded { .. } | RunState::Queued { resumed: true, .. }
            );
            if waits
                && run.request.quota == *from
                && run.request.execution.as_ref() == Some(execution)
            {
                run.request.quota = to.clone();
            }
        }
    }

    /// Queues a new request.
    pub fn submit(&mut self, request: AgentRequest, now: Instant) -> AgentRunId {
        let id = AgentRunId(self.next_id);
        self.next_id += 1;
        let seq = self.bump_seq();
        self.runs.insert(
            id,
            Run {
                request,
                state: RunState::Queued {
                    since: now,
                    seq,
                    resumed: false,
                },
            },
        );
        id
    }

    /// Removes a run in any state (finished, cancelled, killed) and frees its
    /// slot if it held one.
    pub fn release(&mut self, id: AgentRunId) -> Result<AgentRequest, SchedulerError> {
        self.runs
            .remove(&id)
            .map(|run| run.request)
            .ok_or(SchedulerError::UnknownRun(id))
    }

    /// A working agent starts waiting: its slot is freed.
    pub fn yield_slot(
        &mut self,
        id: AgentRunId,
        reason: WaitReason,
        now: Instant,
    ) -> Result<(), SchedulerError> {
        let run = self
            .runs
            .get_mut(&id)
            .ok_or(SchedulerError::UnknownRun(id))?;
        if !matches!(run.state, RunState::Running { .. }) {
            return Err(SchedulerError::NotRunning(id));
        }
        run.state = RunState::Yielded { since: now, reason };
        Ok(())
    }

    /// The wait is over: the agent queues again, ahead of fresh requests.
    pub fn resume(&mut self, id: AgentRunId, now: Instant) -> Result<(), SchedulerError> {
        let seq = self.next_seq;
        let run = self
            .runs
            .get_mut(&id)
            .ok_or(SchedulerError::UnknownRun(id))?;
        if !matches!(run.state, RunState::Yielded { .. }) {
            return Err(SchedulerError::NotYielded(id));
        }
        run.state = RunState::Queued {
            since: now,
            seq,
            resumed: true,
        };
        self.next_seq += 1;
        Ok(())
    }

    /// Grants every slot both levels agree on. Returns the newly running runs,
    /// in grant order.
    pub fn schedule(&mut self, now: Instant) -> Vec<AgentRunId> {
        let mut usage = self.usage();
        let mut granted = Vec::new();

        // Phase 1: resuming agents, first come first served.
        let mut resumed: Vec<(u64, AgentRunId)> = self
            .runs
            .iter()
            .filter_map(|(id, run)| match run.state {
                RunState::Queued {
                    seq, resumed: true, ..
                } => Some((seq, *id)),
                _ => None,
            })
            .collect();
        resumed.sort_unstable();
        for (_, id) in resumed {
            let request = &self.runs[&id].request;
            if usage.blocker(request, &self.limits, &self.paused).is_none() {
                usage.add(request);
                self.start(id, now);
                granted.push(id);
            }
        }

        // Phase 2: fresh requests, round-robin across projects.
        let mut by_project: BTreeMap<ProjectId, Vec<(Reverse<i32>, u64, AgentRunId)>> =
            BTreeMap::new();
        for (id, run) in &self.runs {
            if let RunState::Queued {
                seq,
                resumed: false,
                ..
            } = run.state
                && !run.request.background
            {
                by_project
                    .entry(run.request.project.clone())
                    .or_default()
                    .push((Reverse(run.request.priority), seq, *id));
            }
        }
        for candidates in by_project.values_mut() {
            candidates.sort_unstable();
        }

        loop {
            let projects: Vec<ProjectId> = by_project.keys().cloned().collect();
            let start = match &self.last_served {
                Some(last) => projects.partition_point(|p| p <= last),
                None => 0,
            };
            let mut progress = false;
            for project in projects[start..].iter().chain(&projects[..start]) {
                let Some(candidates) = by_project.get_mut(project) else {
                    continue;
                };
                let pick = candidates.iter().position(|(_, _, id)| {
                    usage
                        .blocker(&self.runs[id].request, &self.limits, &self.paused)
                        .is_none()
                });
                if let Some(pos) = pick {
                    let (_, _, id) = candidates.remove(pos);
                    usage.add(&self.runs[&id].request);
                    self.start(id, now);
                    granted.push(id);
                    self.last_served = Some(project.clone());
                    progress = true;
                }
            }
            by_project.retain(|_, candidates| !candidates.is_empty());
            if !progress {
                break;
            }
        }

        // Phase 3: background requests, oldest first, only when no foreground request
        // still waits for a slot they would compete for.
        let mut background: Vec<(u64, AgentRunId)> = self
            .runs
            .iter()
            .filter_map(|(id, run)| match run.state {
                RunState::Queued {
                    seq,
                    resumed: false,
                    ..
                } if run.request.background => Some((seq, *id)),
                _ => None,
            })
            .collect();
        background.sort_unstable();
        for (_, id) in background {
            let request = &self.runs[&id].request;
            if usage.blocker(request, &self.limits, &self.paused).is_some()
                || self.foreground_waits_for(request)
            {
                continue;
            }
            usage.add(request);
            self.start(id, now);
            granted.push(id);
        }

        granted
    }

    /// Whether a queued foreground request could use the slot `background` would take:
    /// one whose quota is not paused and that shares a limit with it (the total, or the
    /// limit of the same quota).
    fn foreground_waits_for(&self, background: &AgentRequest) -> bool {
        self.runs.values().any(|run| {
            matches!(run.state, RunState::Queued { .. })
                && !run.request.background
                && !self.paused.contains(&run.request.quota)
                && (self.limits.total.is_some()
                    || (run.request.quota == background.quota
                        && self.limits.quota_limit(&background.quota).is_some()))
        })
    }

    pub fn state(&self, id: AgentRunId) -> Option<AgentState> {
        self.runs.get(&id).map(|run| match run.state {
            RunState::Queued { since, resumed, .. } => AgentState::Queued { since, resumed },
            RunState::Running { since } => AgentState::Running { since },
            RunState::Yielded { since, reason } => AgentState::Yielded { since, reason },
        })
    }

    pub fn request(&self, id: AgentRunId) -> Option<&AgentRequest> {
        self.runs.get(&id).map(|run| &run.request)
    }

    /// Queued requests (by id) with the reason each one waits.
    pub fn queued(&self) -> Vec<QueuedAgent> {
        let usage = self.usage();
        self.runs
            .iter()
            .filter_map(|(id, run)| match run.state {
                RunState::Queued { since, resumed, .. } => Some(QueuedAgent {
                    id: *id,
                    request: run.request.clone(),
                    since,
                    resumed,
                    reason: usage
                        .blocker(&run.request, &self.limits, &self.paused)
                        .unwrap_or(QueueReason::Ready),
                }),
                _ => None,
            })
            .collect()
    }

    /// Use of each harness/account: every quota with a limit, a pause or a run, sorted.
    pub fn quota_usage(&self) -> Vec<QuotaUsage> {
        fn entry<'a>(
            map: &'a mut BTreeMap<String, QuotaUsage>,
            scheduler: &Scheduler,
            quota: &QuotaKey,
        ) -> &'a mut QuotaUsage {
            map.entry(quota.to_string()).or_insert_with(|| QuotaUsage {
                quota: quota.clone(),
                running: 0,
                waiting: 0,
                queued: 0,
                limit: scheduler.limits.quota_limit(quota),
                paused: scheduler.paused.contains(quota),
            })
        }
        let mut by_quota: BTreeMap<String, QuotaUsage> = BTreeMap::new();
        for quota in self.limits.per_quota.keys().chain(self.paused.iter()) {
            entry(&mut by_quota, self, quota);
        }
        for run in self.runs.values() {
            let usage = entry(&mut by_quota, self, &run.request.quota);
            match run.state {
                RunState::Running { .. } => usage.running += 1,
                RunState::Yielded { .. } => usage.waiting += 1,
                RunState::Queued { .. } => usage.queued += 1,
            }
        }
        by_quota.into_values().collect()
    }

    pub fn running(&self) -> Vec<AgentRunId> {
        self.ids_where(|state| matches!(state, RunState::Running { .. }))
    }

    pub fn yielded(&self) -> Vec<AgentRunId> {
        self.ids_where(|state| matches!(state, RunState::Yielded { .. }))
    }

    /// Yielded agents waiting on a human for at least `long_wait_after`.
    /// Empty when no delay is configured.
    pub fn long_waits(&self, now: Instant) -> Vec<LongWait> {
        let Some(delay) = self.limits.long_wait_after else {
            return Vec::new();
        };
        self.runs
            .iter()
            .filter_map(|(id, run)| match run.state {
                RunState::Yielded { since, reason } if reason.is_human() => {
                    let waited = now.saturating_duration_since(since);
                    (waited >= delay).then(|| LongWait {
                        id: *id,
                        project: run.request.project.clone(),
                        reason,
                        since,
                        waited,
                    })
                }
                _ => None,
            })
            .collect()
    }

    /// Number of working agents.
    pub fn running_total(&self) -> usize {
        self.usage().total
    }

    pub fn running_for_quota(&self, quota: &QuotaKey) -> usize {
        self.usage().by_quota.get(quota).copied().unwrap_or(0)
    }

    pub fn running_for_project(&self, project: &ProjectId) -> usize {
        self.usage().by_project.get(project).copied().unwrap_or(0)
    }

    fn usage(&self) -> Usage {
        let mut usage = Usage::default();
        for run in self.runs.values() {
            if matches!(run.state, RunState::Running { .. }) {
                usage.add(&run.request);
            }
        }
        usage
    }

    fn ids_where(&self, predicate: impl Fn(&RunState) -> bool) -> Vec<AgentRunId> {
        self.runs
            .iter()
            .filter(|(_, run)| predicate(&run.state))
            .map(|(id, _)| *id)
            .collect()
    }

    fn start(&mut self, id: AgentRunId, now: Instant) {
        if let Some(run) = self.runs.get_mut(&id) {
            run.state = RunState::Running { since: now };
        }
    }

    fn bump_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        seq
    }
}

#[cfg(test)]
mod tests;
