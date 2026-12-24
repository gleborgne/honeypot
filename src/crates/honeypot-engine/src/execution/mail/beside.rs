//! Mail between two runs of the same task. An agent of the other run is named by its address,
//! `dev-1 of <run>`: the id of an agent means something only in its own run.

use std::sync::Arc;

use honeypot_core::{AgentMailSent, ExecutionEvent, ExecutionId, ExecutionStatus};

use crate::error::EngineError;
use crate::execution::ctx::ExecutionCtx;
use crate::journal::Journal;
use crate::messages::new_message_id;
use crate::sync::lock;
use crate::tools::{AgentId, AgentInfo, ToolError, ToolErrorCode};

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

    /// Tells `notice` to an agent of another run. A run the service left in the middle of its
    /// work finds it in its journal once it goes on; for one that is over, nobody is left.
    pub(super) fn tell_beside(
        &self,
        from: &str,
        address: &str,
        notice: &NewMail,
    ) -> Result<(), ToolError> {
        // Nobody takes that run up again at the same moment.
        let _guard = lock(&self.services.reopening);
        if let Some((run, author)) = self.agent_beside(address) {
            return run.post(from, "HoneyPot", &author, notice).map(|_| ());
        }
        let Some((agent, run)) = address.rsplit_once(OF) else {
            return Ok(());
        };
        if self.services.execution(&ExecutionId::from(run)).is_some() {
            return Ok(());
        }
        self.leave_for(from, agent, &ExecutionId::from(run), notice)
            .map_err(|e| ToolError::new(ToolErrorCode::Internal, e.to_string()))
    }

    fn leave_for(
        &self,
        from: &str,
        agent: &str,
        run: &ExecutionId,
        notice: &NewMail,
    ) -> Result<(), EngineError> {
        // The runs of a task share its folder.
        let events = self.folder.run_events(run);
        if !events.exists() {
            return Ok(());
        }
        let journal = Journal::open(&events, run.clone(), self.services.events.clone())?;
        let waits = journal.with_state(|state| state.lifecycle == ExecutionStatus::Interrupted);
        if waits {
            journal.append(ExecutionEvent::AgentMailSent(AgentMailSent {
                id: new_message_id(),
                to: agent.to_owned(),
                from: from.to_owned(),
                from_name: "HoneyPot".to_owned(),
                text: notice.text.clone(),
                needs_reply: false,
                reply_to: notice.reply_to.clone(),
                deadline: None,
            }))?;
        }
        Ok(())
    }

    /// This run is over: the agents of the other runs hear of the requests it leaves unread.
    /// An agent the human still talks to may read its own: its end says what became of them.
    pub fn tell_the_other_runs(&self) {
        let unread: Vec<_> = self.journal.with_state(|state| {
            state
                .mail
                .iter()
                .filter(|m| m.outcome.is_none() && m.mail.needs_reply)
                .map(|m| m.mail.clone())
                .collect()
        });
        // Not the status: an agent that was starting when the run stopped still looks at work.
        let talking = self.talking();
        for request in &unread {
            let reader = AgentId::from(request.to.as_str());
            if !talking.contains(&reader) {
                self.tell_lost(&reader, request);
            }
        }
    }
}
