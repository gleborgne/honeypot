//! Mail between two runs of the same task. An agent of the other run is named by its address,
//! `dev-1 of <run>`: the id of an agent means something only in its own run.

use std::sync::Arc;

use honeypot_core::ExecutionId;

use crate::execution::ctx::ExecutionCtx;
use crate::tools::{AgentId, AgentInfo, ToolError};

use super::{Delivered, NewMail};

const OF: &str = " of ";

/// Whether `author`, the address of an agent, belongs to the run `run`.
pub(crate) fn is_of_run(author: &str, run: &str) -> bool {
    author
        .rsplit_once(OF)
        .is_some_and(|(_, author)| author == run)
}

impl ExecutionCtx {
    /// How the agents of the other runs name `agent`.
    pub(super) fn address(&self, agent: &AgentId) -> String {
        format!("{agent}{OF}{}", self.id)
    }

    /// Another run of the same task, while it is open.
    fn run_beside(&self, id: &str) -> Option<Arc<Self>> {
        self.services
            .execution(&ExecutionId::from(id))
            .filter(|run| run.task.id == self.task.id)
    }

    /// The live agent of another run at this address.
    pub(super) fn agent_beside(&self, address: &str) -> Option<(Arc<Self>, AgentId)> {
        let (agent, run) = address.rsplit_once(OF)?;
        let run = self.run_beside(run)?;
        let agent = AgentId::from(agent);
        let live = run.with_agent(&agent, |e| e.info.status.is_live())?;
        live.then_some((run, agent))
    }

    /// Whether `to` names another run of the task, or an agent of one.
    pub fn is_beside(&self, to: &str) -> bool {
        self.run_beside(to).is_some() || self.agent_beside(to).is_some()
    }

    /// Delivers a message to one agent of another run, or to the first agents of the run `to`.
    /// Empty: nobody lives there.
    pub fn deliver_beside(
        &self,
        from: &AgentInfo,
        to: &str,
        mail: &NewMail,
    ) -> Result<Vec<Delivered>, ToolError> {
        let from = self.address(&from.id);
        if let Some((run, agent)) = self.agent_beside(to) {
            let sent = run.post(&from, &from, &agent, mail)?;
            return Ok(sent.into_iter().collect());
        }
        let Some(run) = self.run_beside(to) else {
            return Ok(Vec::new());
        };
        let mut sent = Vec::new();
        for agent in run.agents() {
            if agent.parent.is_none() && agent.status.is_live() {
                sent.extend(run.post(&from, &from, &agent.id, mail)?);
            }
        }
        Ok(sent)
    }

    /// This run is over: the agents of the other runs hear of the requests it leaves unread.
    /// Its own agents are over too.
    pub fn tell_the_other_runs(&self) {
        let unread: Vec<_> = self.journal.with_state(|state| {
            state
                .mail
                .iter()
                .filter(|m| m.outcome.is_none() && m.mail.needs_reply)
                .map(|m| m.mail.clone())
                .collect()
        });
        for request in &unread {
            self.tell_lost(&AgentId::from(request.to.as_str()), request);
        }
    }
}
