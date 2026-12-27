//! Mail between two runs: of the same task, or of two tasks that share a project. An agent of
//! the other run is named by its address, `dev-1 of <run>`: the id of an agent means something
//! only in its own run.

use std::sync::Arc;

use honeypot_core::{AgentMailSent, ExecutionEvent, ExecutionId, ExecutionStatus, TaskId};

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

/// Writes `notice` in the journal of a run the service left in the middle of its work.
fn leave(journal: &Journal, from: &str, agent: &str, notice: &NewMail) -> Result<(), EngineError> {
    if journal.with_state(|state| state.lifecycle == ExecutionStatus::Interrupted) {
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

impl ExecutionCtx {
    /// How the agents of the other runs name `agent`.
    pub(super) fn address(&self, agent: &AgentId) -> String {
        format!("{agent}{OF}{}", self.id)
    }

    /// `to` without the run when it is the address of an agent of this one.
    pub fn own_address<'a>(&self, to: &'a str) -> &'a str {
        match to.trim().rsplit_once(OF) {
            Some((agent, run)) if run == self.id.as_str() => agent,
            _ => to.trim(),
        }
    }

    /// Whether the agents of this run may write to those of the task `task`.
    fn reaches(&self, task: &TaskId) -> bool {
        let host = || self.services.task_host();
        *task == self.task.id || host().is_some_and(|h| h.reaches(&self.task.id, task))
    }

    /// The other open runs of the task `id`. Not those that only read: their agents receive no
    /// message.
    fn runs_of_task(&self, id: &str) -> Vec<Arc<Self>> {
        let mut runs: Vec<Arc<Self>> = lock(&self.services.executions)
            .values()
            .filter(|run| run.task.id.as_str() == id && run.id != self.id)
            .filter(|run| !run.resolved.read_only)
            .cloned()
            .collect();
        // Not under the lock: the host reads its own.
        runs.retain(|run| self.reaches(&run.task.id));
        runs
    }

    /// Another run the caller reaches, while it is open.
    fn run_beside(&self, id: &str) -> Option<Arc<Self>> {
        self.services
            .execution(&ExecutionId::from(id))
            .filter(|run| self.reaches(&run.task.id))
    }

    /// The live agent of another run at this address.
    pub(super) fn agent_beside(&self, address: &str) -> Option<(Arc<Self>, AgentId)> {
        let (agent, run) = address.rsplit_once(OF)?;
        let run = self.run_beside(run)?;
        let agent = AgentId::from(agent);
        let live = run.with_agent(&agent, |e| e.info.status.is_live())?;
        live.then_some((run, agent))
    }

    /// Whether `to` names another run, an agent of one, or a task with one.
    pub fn is_beside(&self, to: &str) -> bool {
        self.run_beside(to).is_some()
            || self.agent_beside(to).is_some()
            || !self.runs_of_task(to).is_empty()
    }

    /// Delivers a message to one agent of another run, or to the first agents of the run `to`,
    /// or of the runs of the task `to`.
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
        let runs = match self.run_beside(to) {
            Some(run) => vec![run],
            None => self.runs_of_task(to),
        };
        let mut sent = Vec::new();
        for run in runs {
            for agent in run.agents() {
                if agent.parent.is_none() && agent.status.is_live() {
                    sent.extend(run.post(&from, &from, &agent.id, mail)?);
                }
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
        let run = ExecutionId::from(run);
        let left = match self.services.execution(&run) {
            // Only there for the human to talk to one of its agents: it may still go on later.
            Some(open) if !open.is_driven() => leave(&open.journal, from, agent, notice),
            Some(_) => Ok(()),
            None => self.leave_for(from, agent, &run, notice),
        };
        left.map_err(|e| ToolError::new(ToolErrorCode::Internal, e.to_string()))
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
        leave(&journal, from, agent, notice)
    }

    /// This run is over: the agents of the other runs hear of the requests it leaves unread, and
    /// of those it read without an answer, when they were promised to hear of it.
    pub fn tell_the_other_runs(&self) {
        self.tell_unread();
        self.tell_unanswered();
    }

    /// Nobody waits for the deadline of a run that is over.
    fn tell_unanswered(&self) {
        let open: Vec<_> = self.journal.with_state(|state| {
            let read = (state.mail.iter()).filter(|m| m.is_open() && m.outcome.is_some());
            read.filter(|m| m.mail.deadline.is_some() && m.mail.from.contains(OF))
                .map(|m| m.mail.clone())
                .collect()
        });
        for request in open {
            if self.mail_overdue(&request.id) {
                let reader = AgentId::from(request.to.as_str());
                self.tell_author(&reader, &request, |from, _| {
                    format!(
                        "The run of {from} ended without an answer to your request {}. Go on \
                         without it, or ask the human if only they can decide.",
                        request.id
                    )
                });
            }
        }
    }

    /// An agent the human still talks to may read its own: its end says what became of them.
    fn tell_unread(&self) {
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
