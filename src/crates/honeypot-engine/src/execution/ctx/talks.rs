//! Talks: the human writes to an agent that has finished, and it works again for them,
//! whether its run still goes on or is over.
//!
//! A run stays in memory as long as its steps are driven or one of its agents is in a talk.
//! Lock order: `Services::executions`, then `ExecutionCtx::talks`; no other lock is taken
//! under them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use honeypot_core::{ExecutionEvent, ExecutionId};
use tokio::task::AbortHandle;

use crate::sync::lock;
use crate::tools::{AgentId, AgentStatus};

use super::ExecutionCtx;

/// Why the requests of an agent are withdrawn at the end of a talk.
const TALK_OVER: &str = "the agent finished answering";

#[derive(Debug)]
pub(super) struct Talks {
    /// The steps of the run are driven.
    driven: bool,
    /// The task of each agent in a talk, once it started.
    open: BTreeMap<AgentId, Option<AbortHandle>>,
}

impl Default for Talks {
    fn default() -> Self {
        Self {
            driven: true,
            open: BTreeMap::new(),
        }
    }
}

/// One agent in a talk. However the talk ends, dropping it gives the agent its status back
/// and lets the run leave the memory when nothing else holds it.
pub(crate) struct Talk {
    ctx: Arc<ExecutionCtx>,
    agent: AgentId,
    /// What the agent was before.
    before: AgentStatus,
}

impl Talk {
    /// `None`: the agent is in one already, or the run is in memory under another form.
    pub fn open(ctx: &Arc<ExecutionCtx>, agent: &AgentId, before: AgentStatus) -> Option<Self> {
        let mut executions = lock(&ctx.services.executions);
        let mut talks = lock(&ctx.talks);
        let known = executions
            .entry(ctx.id.clone())
            .or_insert_with(|| Arc::clone(ctx));
        if !Arc::ptr_eq(known, ctx) || talks.open.contains_key(agent) {
            return None;
        }
        talks.open.insert(agent.clone(), None);
        Some(Self {
            ctx: Arc::clone(ctx),
            agent: agent.clone(),
            before,
        })
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        let (ctx, agent) = (&self.ctx, &self.agent);
        if let Some((step, inbox)) = ctx.with_agent(agent, |e| {
            e.live = None;
            (e.info.step.clone(), Arc::clone(&e.inbox))
        }) {
            for late in inbox.close() {
                let journaled = ctx.append(ExecutionEvent::AgentError {
                    step: step.clone(),
                    agent: agent.to_string(),
                    message: format!("message {} was not delivered", late.id),
                });
                if let Err(e) = journaled {
                    tracing::warn!(%agent, error = %e, "journaling a message left unread");
                }
            }
        }
        if let Err(e) = ctx.withdraw_requests_of(agent, TALK_OVER) {
            tracing::warn!(%agent, error = %e, "journaling the withdrawn requests");
        }
        ctx.release_all_claims(agent);
        ctx.set_agent_status(agent, self.before);
        let mut executions = lock(&ctx.services.executions);
        let mut talks = lock(&ctx.talks);
        talks.open.remove(agent);
        if !talks.driven && talks.open.is_empty() {
            ctx.leave(&mut executions);
        }
    }
}

impl ExecutionCtx {
    /// The run is over: it is only in memory for a talk.
    pub fn without_driver(self) -> Self {
        lock(&self.talks).driven = false;
        self.done.send_replace(true);
        self
    }

    /// Whether the steps of the run are driven.
    pub fn is_driven(&self) -> bool {
        lock(&self.talks).driven
    }

    /// The steps are over: the run leaves the memory, unless an agent is in a talk.
    pub fn driver_left(&self) {
        let mut executions = lock(&self.services.executions);
        let mut talks = lock(&self.talks);
        talks.driven = false;
        if talks.open.is_empty() {
            self.leave(&mut executions);
        }
    }

    /// Only this form of the run: it may be back in memory under another one already.
    fn leave(&self, executions: &mut HashMap<ExecutionId, Arc<ExecutionCtx>>) {
        let known = executions.get(&self.id);
        if known.is_some_and(|known| std::ptr::eq(Arc::as_ptr(known), self)) {
            executions.remove(&self.id);
        }
    }

    pub fn is_in_talk(&self, agent: &AgentId) -> bool {
        lock(&self.talks).open.contains_key(agent)
    }

    /// The task of the talk with `agent` started.
    pub fn talk_started(&self, agent: &AgentId, task: AbortHandle) {
        if let Some(talk) = lock(&self.talks).open.get_mut(agent) {
            *talk = Some(task);
        }
    }

    /// The agents in a talk and those they created: they do not depend on the steps.
    pub fn talking(&self) -> BTreeSet<AgentId> {
        let open: Vec<AgentId> = lock(&self.talks).open.keys().cloned().collect();
        let mut out = BTreeSet::new();
        for agent in open {
            out.extend(self.descendants(&agent));
            out.insert(agent);
        }
        out
    }

    /// Ends every talk. Returns the tasks told to stop.
    pub async fn stop_talks(&self, reason: &str) -> Vec<AbortHandle> {
        let open: Vec<(AgentId, Option<AbortHandle>)> = lock(&self.talks)
            .open
            .iter()
            .map(|(agent, task)| (agent.clone(), task.clone()))
            .collect();
        let mut stopped = Vec::new();
        for (agent, task) in open {
            if let Some(task) = task {
                task.abort();
                stopped.push(task);
            }
            self.stop_descendants(&agent, reason).await;
            if let Some(slot) = self.with_agent(&agent, |e| Arc::clone(&e.slot)) {
                slot.release().await;
            }
        }
        stopped
    }
}
