//! Async (tokio) wrappers around the pure state machines, with RAII guards.
//!
//! The shared state sits behind a `std::sync::Mutex` that is never held across
//! an `.await`. Grants are delivered through one-shot channels. Every guard is
//! created *before* waiting, so dropping a pending future (cancellation) cleans
//! up the request.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use honeypot_core::{ExecutionId, ProjectId};
use tokio::sync::oneshot;

use super::check_lock::{CheckLockTable, CheckTicket};
use super::state::{
    AgentRequest, AgentRunId, AgentState, LongWait, QueuedAgent, QuotaKey, Scheduler,
    SchedulerLimits, WaitReason,
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // The state stays consistent even if a holder panicked: every mutation is
    // a single call into the pure state machine.
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug)]
struct Shared {
    core: Scheduler,
    waiters: HashMap<AgentRunId, oneshot::Sender<()>>,
}

impl Shared {
    /// Grants every free slot and wakes the granted waiters.
    fn pump(&mut self) {
        for id in self.core.schedule(Instant::now()) {
            if let Some(tx) = self.waiters.remove(&id) {
                // If the receiver is gone, its guard is being dropped and will
                // release the slot right after.
                let _ = tx.send(());
            }
        }
    }
}

/// Cloneable async handle on the scheduler.
#[derive(Debug, Clone)]
pub struct SchedulerHandle {
    shared: Arc<Mutex<Shared>>,
}

impl SchedulerHandle {
    pub fn new(limits: SchedulerLimits) -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared {
                core: Scheduler::new(limits),
                waiters: HashMap::new(),
            })),
        }
    }

    /// Queues a request. The returned [`PendingAgent`] knows its id right
    /// away (to show the queue) and resolves into a [`Permit`].
    pub fn request(&self, request: AgentRequest) -> PendingAgent {
        let (tx, rx) = oneshot::channel();
        let mut shared = lock(&self.shared);
        let id = shared.core.submit(request, Instant::now());
        shared.waiters.insert(id, tx);
        shared.pump();
        drop(shared);
        PendingAgent {
            guard: RunGuard {
                handle: self.clone(),
                id,
            },
            rx,
        }
    }

    /// Queues a request and waits for its slot.
    pub async fn acquire(&self, request: AgentRequest) -> Permit {
        self.request(request).granted().await
    }

    /// Config reload.
    pub fn set_limits(&self, limits: SchedulerLimits) {
        self.update(|core| core.set_limits(limits));
    }

    /// Sets (or, with `None`, removes) the limit of one project, keeping the
    /// other limits: what the engine does with the project's `max_agents` when
    /// it starts an execution.
    pub fn set_project_limit(&self, project: ProjectId, limit: Option<usize>) {
        self.update(|core| {
            let mut limits = core.limits().clone();
            match limit {
                Some(limit) => {
                    limits.per_project.insert(project, limit);
                }
                None => {
                    limits.per_project.remove(&project);
                }
            }
            core.set_limits(limits);
        });
    }

    /// Quota exhausted: no new grants on this key.
    pub fn pause_quota(&self, quota: QuotaKey) {
        self.update(|core| {
            core.pause_quota(quota);
        });
    }

    pub fn restore_quota(&self, quota: &QuotaKey) {
        self.update(|core| {
            core.restore_quota(quota);
        });
    }

    /// See [`Scheduler::move_quota`].
    pub fn move_quota(&self, execution: &ExecutionId, from: &QuotaKey, to: &QuotaKey) {
        self.update(|core| core.move_quota(execution, from, to));
    }

    pub fn queued(&self) -> Vec<QueuedAgent> {
        self.inspect(Scheduler::queued)
    }

    /// Human waits older than the configured delay, as of now.
    pub fn long_waits(&self) -> Vec<LongWait> {
        self.inspect(|core| core.long_waits(Instant::now()))
    }

    pub fn state(&self, id: AgentRunId) -> Option<AgentState> {
        self.inspect(|core| core.state(id))
    }

    /// Read-only access to the pure scheduler.
    pub fn inspect<R>(&self, f: impl FnOnce(&Scheduler) -> R) -> R {
        f(&lock(&self.shared).core)
    }

    fn update(&self, f: impl FnOnce(&mut Scheduler)) {
        let mut shared = lock(&self.shared);
        f(&mut shared.core);
        shared.pump();
    }
}

/// Owns a run in the scheduler; dropping it removes the run (any state).
#[derive(Debug)]
struct RunGuard {
    handle: SchedulerHandle,
    id: AgentRunId,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        let mut shared = lock(&self.handle.shared);
        shared.waiters.remove(&self.id);
        let _ = shared.core.release(self.id);
        shared.pump();
    }
}

/// A queued request. Dropping it cancels the request.
#[derive(Debug)]
pub struct PendingAgent {
    guard: RunGuard,
    rx: oneshot::Receiver<()>,
}

impl PendingAgent {
    pub fn id(&self) -> AgentRunId {
        self.guard.id
    }

    /// Waits until both levels grant a slot.
    pub async fn granted(self) -> Permit {
        let PendingAgent { guard, rx } = self;
        // The sender is only dropped unsent by `RunGuard::drop`, which cannot
        // run while we own the guard.
        let _ = rx.await;
        Permit { guard }
    }
}

/// A working agent's slot. Dropping it frees the slot (agent finished).
#[derive(Debug)]
pub struct Permit {
    guard: RunGuard,
}

impl Permit {
    pub fn id(&self) -> AgentRunId {
        self.guard.id
    }

    /// The agent starts waiting (`wait_agent`, `ask_human`, permission): its
    /// slot goes back to the scheduler.
    pub fn yield_slot(self, reason: WaitReason) -> YieldedAgent {
        let Permit { guard } = self;
        {
            let mut shared = lock(&guard.handle.shared);
            let result = shared.core.yield_slot(guard.id, reason, Instant::now());
            debug_assert!(result.is_ok(), "a permit is always running: {result:?}");
            shared.pump();
        }
        YieldedAgent { guard }
    }
}

/// An agent that gave its slot back while waiting. Dropping it removes the run.
#[derive(Debug)]
pub struct YieldedAgent {
    guard: RunGuard,
}

impl YieldedAgent {
    pub fn id(&self) -> AgentRunId {
        self.guard.id
    }

    /// The wait is over: queue again with priority and wait for a slot.
    pub async fn resume(self) -> Permit {
        let YieldedAgent { guard } = self;
        let rx = {
            let (tx, rx) = oneshot::channel();
            let mut shared = lock(&guard.handle.shared);
            shared.waiters.insert(guard.id, tx);
            let result = shared.core.resume(guard.id, Instant::now());
            debug_assert!(
                result.is_ok(),
                "a yielded agent is always yielded: {result:?}"
            );
            shared.pump();
            rx
        };
        let _ = rx.await;
        Permit { guard }
    }
}

struct CheckShared<K> {
    table: CheckLockTable<K>,
    waiters: HashMap<CheckTicket, oneshot::Sender<()>>,
}

/// Async keyed FIFO lock for `run_check`: one build/test at a time per repository.
pub struct CheckLocks<K> {
    shared: Arc<Mutex<CheckShared<K>>>,
}

impl<K> Clone for CheckLocks<K> {
    fn clone(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<K> fmt::Debug for CheckLocks<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CheckLocks").finish_non_exhaustive()
    }
}

impl<K: Ord + Clone> Default for CheckLocks<K> {
    fn default() -> Self {
        Self {
            shared: Arc::new(Mutex::new(CheckShared {
                table: CheckLockTable::new(),
                waiters: HashMap::new(),
            })),
        }
    }
}

impl<K: Ord + Clone> CheckLocks<K> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Waits for the repository's lock (FIFO). Dropping the future cancels.
    pub async fn lock(&self, key: K) -> CheckGuard<K> {
        let (guard, rx) = {
            let mut shared = lock(&self.shared);
            let (ticket, granted) = shared.table.acquire(key);
            let guard = CheckGuard {
                locks: self.clone(),
                ticket,
            };
            if granted {
                drop(shared);
                return guard;
            }
            let (tx, rx) = oneshot::channel();
            shared.waiters.insert(ticket, tx);
            (guard, rx)
        };
        let _ = rx.await;
        guard
    }

    /// Number of requests waiting behind the holder for this repository.
    pub fn waiting(&self, key: &K) -> usize {
        lock(&self.shared).table.waiting(key).len()
    }

    pub fn is_locked(&self, key: &K) -> bool {
        lock(&self.shared).table.holder(key).is_some()
    }
}

/// Holds (or waits for) a repository's check lock. Dropping it releases.
pub struct CheckGuard<K: Ord + Clone> {
    locks: CheckLocks<K>,
    ticket: CheckTicket,
}

impl<K: Ord + Clone> fmt::Debug for CheckGuard<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CheckGuard")
            .field("ticket", &self.ticket)
            .finish()
    }
}

impl<K: Ord + Clone> Drop for CheckGuard<K> {
    fn drop(&mut self) {
        let mut shared = lock(&self.locks.shared);
        shared.waiters.remove(&self.ticket);
        if let Some(next) = shared.table.release(self.ticket)
            && let Some(tx) = shared.waiters.remove(&next)
        {
            // A failed send means the next guard is being dropped and will
            // pass the lock on itself.
            let _ = tx.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use honeypot_core::HarnessKind;
    use tokio::time::timeout;

    use super::*;
    use crate::QueueReason;

    fn claude() -> QuotaKey {
        QuotaKey::harness(HarnessKind::Claude)
    }

    const SHORT: Duration = Duration::from_millis(50);

    #[tokio::test]
    async fn dropping_a_permit_releases_the_slot() {
        let handle = SchedulerHandle::new(SchedulerLimits::default().with_total(1));
        let first = handle.acquire(AgentRequest::new("a", claude())).await;
        let pending = handle.request(AgentRequest::new("a", claude()));
        let waiting_id = pending.id();
        assert_eq!(
            handle.queued()[0].reason,
            QueueReason::TotalLimit { limit: 1 }
        );
        let waiter = tokio::spawn(pending.granted());
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished());

        drop(first);
        let second = timeout(Duration::from_secs(5), waiter)
            .await
            .expect("granted after drop")
            .expect("task ok");
        assert_eq!(second.id(), waiting_id);
        assert_eq!(handle.inspect(Scheduler::running_total), 1);
        drop(second);
        assert_eq!(handle.inspect(Scheduler::running_total), 0);
    }

    #[tokio::test]
    async fn cancelled_request_leaves_the_queue() {
        let handle = SchedulerHandle::new(SchedulerLimits::default().with_total(1));
        let _held = handle.acquire(AgentRequest::new("a", claude())).await;
        let attempt = timeout(SHORT, handle.acquire(AgentRequest::new("a", claude()))).await;
        assert!(attempt.is_err(), "no slot available");
        assert!(
            handle.queued().is_empty(),
            "the dropped future cancelled it"
        );
    }

    #[tokio::test]
    async fn yield_frees_the_slot_and_resume_takes_it_back_first() {
        let handle = SchedulerHandle::new(SchedulerLimits::default().with_total(1));
        let supervisor = handle.acquire(AgentRequest::new("a", claude())).await;
        let sub_agent = handle.request(AgentRequest::new("a", claude()));
        let other = handle.request(AgentRequest::new("a", claude()).with_priority(-1));

        // The supervisor waits on its sub-agent: the sub-agent can start.
        let waiting = supervisor.yield_slot(WaitReason::SubAgents);
        let sub_permit = timeout(Duration::from_secs(5), sub_agent.granted())
            .await
            .expect("sub-agent runs while the supervisor waits");

        // Supervisor resumes: it is queued ahead of `other`.
        let resume = tokio::spawn(waiting.resume());
        tokio::task::yield_now().await;
        drop(sub_permit);
        let supervisor = timeout(Duration::from_secs(5), resume)
            .await
            .expect("supervisor resumed")
            .expect("task ok");
        assert_eq!(
            handle.queued().iter().map(|q| q.id).collect::<Vec<_>>(),
            vec![other.id()]
        );
        drop(supervisor);
        let _other = timeout(Duration::from_secs(5), other.granted())
            .await
            .expect("other granted last");
    }

    #[tokio::test]
    async fn pause_and_limit_changes_wake_waiters() {
        let handle = SchedulerHandle::new(SchedulerLimits::default().with_total(0));
        handle.pause_quota(claude());
        let pending = handle.request(AgentRequest::new("a", claude()));
        assert_eq!(handle.queued()[0].reason, QueueReason::QuotaPaused);
        handle.set_limits(SchedulerLimits::default().with_total(1));
        assert_eq!(
            handle.queued()[0].reason,
            QueueReason::QuotaPaused,
            "still paused"
        );
        handle.restore_quota(&claude());
        let _permit = timeout(Duration::from_secs(5), pending.granted())
            .await
            .expect("granted after restore");
    }

    #[tokio::test]
    async fn check_lock_is_fifo_per_repository() {
        let locks: CheckLocks<String> = CheckLocks::new();
        let order = Arc::new(Mutex::new(Vec::new()));
        let first = locks.lock("repo".to_owned()).await;
        let _other_repo = timeout(SHORT, locks.lock("other".to_owned()))
            .await
            .expect("another repository is independent");

        let mut tasks = Vec::new();
        for i in 0..4 {
            let task_locks = locks.clone();
            let order = Arc::clone(&order);
            tasks.push(tokio::spawn(async move {
                let _guard = task_locks.lock("repo".to_owned()).await;
                lock(&order).push(i);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }));
            // Make sure each task queues before the next one.
            while locks.waiting(&"repo".to_owned()) < i + 1 {
                tokio::task::yield_now().await;
            }
        }
        drop(first);
        for task in tasks {
            timeout(Duration::from_secs(5), task)
                .await
                .expect("task done")
                .expect("task ok");
        }
        assert_eq!(*lock(&order), vec![0, 1, 2, 3]);
        assert!(!locks.is_locked(&"repo".to_owned()));
    }

    #[tokio::test]
    async fn cancelled_check_lock_waiter_is_skipped() {
        let locks: CheckLocks<&'static str> = CheckLocks::new();
        let held = locks.lock("repo").await;
        assert!(timeout(SHORT, locks.lock("repo")).await.is_err());
        assert_eq!(locks.waiting(&"repo"), 0);
        drop(held);
        let _again = timeout(SHORT, locks.lock("repo"))
            .await
            .expect("lock free again");
    }
}
