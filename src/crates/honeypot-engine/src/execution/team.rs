//! The agent tree: who created whom, within which limits, and with which rights.
//!
//! Every agent of a run may create agents. The parent is always the caller, a child never
//! has more rights than its parent, an agent is finished when its whole branch is, and
//! stopping an agent stops its descendants.

mod rights;
mod rouse;
pub(crate) mod runs_on;
mod spawn;
#[cfg(test)]
mod tests;
mod tree;
mod waiting;
mod wake;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use honeypot_core::ExecutionId;
use tokio::sync::{Notify, watch};
use tokio::task::AbortHandle;
use tokio::time::Instant;

use crate::sync::lock;
use crate::tools::{AgentId, SubAgentResult};

pub(crate) use rights::{Crew, Grant};
pub(crate) use rouse::rouse;
pub(crate) use spawn::{SpawnSpec, spawn};
pub(crate) use waiting::Until;
pub(crate) use wake::{NO_REPORT, mail_text};

/// Levels of agents below the first agent of a step.
pub(crate) const MAX_DEPTH: u32 = 3;
/// Agents created by agents in one run.
pub(crate) const MAX_SUB_AGENTS: usize = 40;
/// From the end of a child wanted early to the wake-up of its parent.
pub(crate) const EARLY_NEWS_DELAY: Duration = Duration::from_secs(5);

/// The end of a sub-agent, reached once: it finished or it was stopped, whichever is first.
#[derive(Debug)]
pub(crate) struct Ending {
    claimed: AtomicBool,
    /// The result and when it came. One value: nobody sees one without the other.
    result: watch::Sender<Option<(Instant, SubAgentResult)>>,
}

impl Ending {
    pub fn new() -> Self {
        Self {
            claimed: AtomicBool::new(false),
            result: watch::Sender::new(None),
        }
    }

    /// True for the only caller that may publish the result.
    pub fn claim(&self) -> bool {
        !self.claimed.swap(true, Ordering::SeqCst)
    }

    pub fn publish(&self, result: SubAgentResult) {
        self.result.send_replace(Some((Instant::now(), result)));
    }

    fn at(&self) -> Option<Instant> {
        self.result.borrow().as_ref().map(|(at, _)| *at)
    }

    fn result(&self) -> Option<SubAgentResult> {
        self.result
            .borrow()
            .as_ref()
            .map(|(_, result)| result.clone())
    }
}

/// What the agent that creates another one expects of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Needs {
    /// It can do without it: its failure waits for the end of the others.
    pub optional: bool,
    /// It uses its result before the others end.
    pub early: bool,
    /// One piece of work: once it succeeds, it leaves the lists of the user.
    pub worker: bool,
}

#[derive(Debug)]
struct Child {
    key: Option<String>,
    ending: Arc<Ending>,
    task: AbortHandle,
    /// The parent already read the result.
    told: bool,
    /// A whole run (`runs`): its id stands for the agent id.
    run: bool,
    needs: Needs,
    /// Calls of `wait_agent` waiting for it: they get its result.
    waits: usize,
}

impl Child {
    /// It failed, the parent needs it and does not know yet.
    fn is_bad_news(&self) -> bool {
        !self.told
            && !self.needs.optional
            && self.waits == 0
            && (self.ending.result.borrow().as_ref()).is_some_and(|(_, r)| !r.succeeded)
    }

    fn has_ended(&self) -> bool {
        self.ending.at().is_some()
    }

    /// Its result is there, and the parent wants it before the others end.
    fn is_early_news(&self) -> bool {
        !self.told && self.needs.early && self.waits == 0 && self.has_ended()
    }
}

/// The agents one agent created, and the runs it started.
#[derive(Debug, Default)]
pub(crate) struct Team {
    children: Mutex<BTreeMap<AgentId, Child>>,
    /// Wakes the agent while it sleeps: a child ended or a message arrived.
    pub wake: Notify,
    /// Moves each time there is news, for the tool calls that wait.
    changes: watch::Sender<u64>,
    /// How many times one call of `wait_agent` brought news that ends the others.
    cuts: AtomicU64,
    last_cut: Mutex<Option<Instant>>,
    /// The agent is over: it creates nothing any more.
    closed: AtomicBool,
    /// Supervisors: `complete_step` was accepted.
    completed: AtomicBool,
    /// Supervisors: the human stopped everything from the question about one of the agents,
    /// which had failed for this reason.
    given_up: watch::Sender<Option<String>>,
}

impl Team {
    pub fn complete(&self) {
        self.completed.store(true, Ordering::SeqCst);
    }

    pub fn is_completed(&self) -> bool {
        self.completed.load(Ordering::SeqCst)
    }

    pub fn give_up(&self, reason: String) {
        self.given_up.send_replace(Some(reason));
    }

    /// Ends when the human wants none of the work, with the reason.
    pub async fn given_up(&self) -> String {
        let mut changes = self.given_up.subscribe();
        let reason = changes.wait_for(Option::is_some).await;
        // The sender is `self`: it outlives the wait.
        reason.ok().and_then(|r| r.clone()).unwrap_or_default()
    }

    pub fn running(&self) -> Vec<AgentId> {
        lock(&self.children)
            .iter()
            .filter(|(_, c)| !c.has_ended())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The result of `child` once it ended. The first `None`: not a child.
    pub fn result(&self, child: &AgentId) -> Option<Option<SubAgentResult>> {
        lock(&self.children).get(child).map(|c| c.ending.result())
    }

    /// A child has just ended, or another agent expects something: the agent may sleep or wait
    /// for it.
    pub fn has_news(&self) {
        self.changes.send_modify(|n| *n += 1);
        self.wake.notify_one();
    }

    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub fn mark_told(&self, ids: impl IntoIterator<Item = AgentId>) {
        let mut children = lock(&self.children);
        for id in ids {
            if let Some(child) = children.get_mut(&id) {
                child.told = true;
            }
        }
    }

    /// The results the agent has not read yet; it is considered to know them from now on.
    fn take_untold(&self) -> Vec<SubAgentResult> {
        self.take(|c| !c.told)
    }

    /// The failures the agent has to hear of while its other agents work.
    fn take_failures(&self) -> Vec<SubAgentResult> {
        self.take(Child::is_bad_news)
    }

    /// A child the agent needs failed, and it does not know.
    pub fn has_failures(&self) -> bool {
        lock(&self.children).values().any(Child::is_bad_news)
    }

    /// When the results wanted early are told: a moment after the first one, for those that end
    /// together to come together.
    pub fn early_news_at(&self) -> Option<Instant> {
        lock(&self.children)
            .values()
            .filter(|c| c.is_early_news())
            .filter_map(|c| c.ending.at())
            .min()
            .map(|first| first + EARLY_NEWS_DELAY)
    }

    fn take(&self, which: impl Fn(&Child) -> bool) -> Vec<SubAgentResult> {
        lock(&self.children)
            .values_mut()
            .filter(|c| which(c))
            .filter_map(|c| {
                let result = c.ending.result()?;
                c.told = true;
                Some(result)
            })
            .collect()
    }

    pub fn has_untold(&self) -> bool {
        lock(&self.children)
            .values()
            .any(|c| !c.told && c.has_ended())
    }

    fn by_key(&self, key: &str) -> Option<AgentId> {
        lock(&self.children)
            .iter()
            .find(|(_, c)| c.key.as_deref() == Some(key))
            .map(|(id, _)| id.clone())
    }

    pub fn add(
        &self,
        id: AgentId,
        key: Option<String>,
        ending: Arc<Ending>,
        task: AbortHandle,
        told: bool,
        needs: Needs,
    ) {
        let child = Child {
            key,
            ending,
            task,
            told,
            run: false,
            needs,
            waits: 0,
        };
        lock(&self.children).insert(id, child);
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Adds a run; `follow` starts the task that publishes its end.
    pub fn add_run(&self, run: &ExecutionId, follow: impl FnOnce(Arc<Ending>) -> AbortHandle) {
        let ending = Arc::new(Ending::new());
        let child = Child {
            key: None,
            ending: Arc::clone(&ending),
            task: follow(ending),
            told: false,
            run: true,
            needs: Needs::default(),
            waits: 0,
        };
        lock(&self.children).insert(AgentId::from(run.as_str()), child);
    }

    pub fn runs(&self) -> Vec<ExecutionId> {
        lock(&self.children)
            .iter()
            .filter(|(_, c)| c.run)
            .map(|(id, _)| ExecutionId::from(id.as_str()))
            .collect()
    }

    /// Stops the run `id`: dropping what follows it cancels it. False when it is not a run
    /// or had already ended.
    pub fn stop_run(&self, id: &AgentId, reason: &str) -> bool {
        let is_run = lock(&self.children).get(id).is_some_and(|c| c.run);
        let stopped = is_run && self.abort(id);
        if stopped {
            let name = id.to_string();
            self.publish(
                id,
                SubAgentResult::failed(id.clone(), name, reason.to_owned()),
            );
        }
        stopped
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    /// The human writes to the agent after its end: it may create agents again.
    pub fn reopen(&self) {
        self.closed.store(false, Ordering::SeqCst);
        self.completed.store(false, Ordering::SeqCst);
    }

    /// Stops the task of `child`; false when it had already ended.
    fn abort(&self, child: &AgentId) -> bool {
        lock(&self.children).get(child).is_some_and(|c| {
            let first = c.ending.claim();
            if first {
                c.task.abort();
            }
            first
        })
    }

    fn publish(&self, child: &AgentId, result: SubAgentResult) {
        if let Some(c) = lock(&self.children).get(child) {
            c.ending.publish(result);
        }
        self.has_news();
    }

    /// The run or the step is over: every child task stops, nobody reads the results.
    /// Returns the tasks told to stop.
    pub fn shut_down(&self) -> Vec<AbortHandle> {
        self.close();
        lock(&self.children)
            .values()
            .filter(|child| child.ending.claim())
            .map(|child| {
                child.task.abort();
                child.task.clone()
            })
            .collect()
    }
}
