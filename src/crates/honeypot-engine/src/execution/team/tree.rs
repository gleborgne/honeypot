//! Walking the agent tree and stopping branches of it.

use std::sync::Arc;

use honeypot_core::ExecutionEvent;

use crate::sync::lock;
use crate::tools::{AgentId, AgentStatus, SubAgentResult};

use crate::execution::ctx::ExecutionCtx;

use super::Team;

impl ExecutionCtx {
    /// The first agent above `id` (itself when nobody created it).
    pub(super) fn root_of(&self, id: &AgentId) -> AgentId {
        let mut current = id.clone();
        while let Some(parent) = self
            .with_agent(&current, |e| e.info.parent.clone())
            .flatten()
        {
            current = parent;
        }
        current
    }

    /// Every agent below `id`, parents before their children.
    pub fn descendants(&self, id: &AgentId) -> Vec<AgentId> {
        let agents = self.agents();
        let mut out = vec![id.clone()];
        let mut next = 0;
        while next < out.len() {
            let parent = out[next].clone();
            out.extend(
                agents
                    .iter()
                    .filter(|a| a.parent.as_ref() == Some(&parent))
                    .map(|a| a.id.clone()),
            );
            next += 1;
        }
        out.remove(0);
        out
    }

    /// Stops everything below `id` (which is over itself). Returns the stopped agents.
    pub async fn stop_descendants(&self, id: &AgentId, reason: &str) -> Vec<AgentId> {
        self.stop_agents(Some(id), || self.descendants(id), reason)
            .await
    }

    /// Stops `id` and everything below it. Returns the stopped agents.
    pub async fn stop_branch(&self, id: &AgentId, reason: &str) -> Vec<AgentId> {
        let branch = || {
            let mut ids = vec![id.clone()];
            ids.extend(self.descendants(id));
            ids
        };
        self.stop_agents(None, branch, reason).await
    }

    async fn stop_agents(
        &self,
        over: Option<&AgentId>,
        branch: impl FnOnce() -> Vec<AgentId>,
        reason: &str,
    ) -> Vec<AgentId> {
        let close = |team: &Team| {
            team.close();
            for run in team.runs() {
                team.stop_run(&AgentId::from(run.as_str()), reason);
            }
        };
        let stopped: Vec<_> = {
            // No agent appears in the branch while it is being stopped.
            let _guard = lock(&self.spawn_lock);
            if let Some(over) = over {
                self.with_agent(over, |e| close(&e.team));
            }
            branch()
                .into_iter()
                .filter_map(|id| {
                    let (info, slot) = self.with_agent(&id, |e| {
                        close(&e.team);
                        (e.info.clone(), Arc::clone(&e.slot))
                    })?;
                    let team = self.with_agent(info.parent.as_ref()?, |e| Arc::clone(&e.team))?;
                    team.abort(&id).then_some((info, slot, team))
                })
                .collect()
        };
        if stopped.is_empty() {
            return Vec::new();
        }
        let withdrawn = self.withdraw_requests(|_, agent| {
            agent.is_some_and(|a| stopped.iter().any(|(info, _, _)| info.id == *a))
        });
        if !withdrawn.is_empty()
            && let Err(e) = self.append(ExecutionEvent::RequestsWithdrawn {
                requests: withdrawn,
                reason: Some(reason.to_owned()),
            })
        {
            tracing::warn!(error = %e, "journaling the withdrawn requests");
        }
        let mut ids = Vec::with_capacity(stopped.len());
        for (info, slot, team) in stopped {
            slot.release().await;
            self.set_agent_status(&info.id, AgentStatus::Failed);
            self.release_all_claims(&info.id);
            team.publish(
                &info.id,
                SubAgentResult::failed(info.id.clone(), info.name, reason.to_owned()),
            );
            ids.push(info.id);
        }
        ids
    }
}
