//! Human messages to the running agents of an execution (§6 "Mode chat").
//!
//! The message is checked, its images are written to the execution's `attachments/`
//! folder, it is journaled as `HumanMessage`, then handed to the agent's live session
//! through its inbox (see `agent::play_turn`, which delivers it mid-turn or at the turn
//! end depending on the harness).

use honeypot_core::{Actor, ExecutionEvent, ExecutionId};
use honeypot_harness::UserMessage;

use super::Engine;
use super::ctx::ExecutionCtx;
use crate::error::EngineError;
use crate::messages::{self, InboxMessage, SentMessage, SessionInfo};
use crate::tools::AgentId;

impl Engine {
    /// Sends a message from the human to `agent` (its id, `dev-1`) of a live execution.
    /// Fails when the agent has no running session (queued, parked or finished).
    pub fn send_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: UserMessage,
    ) -> Result<SentMessage, EngineError> {
        self.live(execution)?
            .send_human_message(agent, message, Actor::Human)
    }

    /// The same, from the concierge of the task. The agent is told who writes.
    pub fn send_concierge_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        text: String,
    ) -> Result<SentMessage, EngineError> {
        self.live(execution)?
            .send_human_message(agent, text.into(), Actor::Concierge)
    }

    /// The live session of `agent`, if it runs one now.
    pub fn agent_session(&self, execution: &ExecutionId, agent: &str) -> Option<SessionInfo> {
        let ctx = self.services.execution(execution)?;
        ctx.with_agent(&AgentId::from(agent.to_owned()), |e| {
            e.live.as_ref().map(|l| l.info(true))
        })
        .flatten()
    }
}

impl ExecutionCtx {
    pub fn send_human_message(
        &self,
        agent: &str,
        mut message: UserMessage,
        by: Actor,
    ) -> Result<SentMessage, EngineError> {
        let id = AgentId::from(agent.to_owned());
        let (step, live) = self
            .with_agent(&id, |e| (e.info.step.clone(), e.live.clone()))
            .ok_or_else(|| EngineError::UnknownAgent(agent.to_owned()))?;
        let live = live.ok_or_else(|| EngineError::AgentNotRunning(agent.to_owned()))?;
        messages::validate(&message, live.accepts_images)?;
        let message_id = messages::new_message_id();
        let dir = self.folder.run_attachments(&self.id);
        let attachments = messages::store_attachments(&dir, &message_id, &message.images)?;
        let delivery = live.delivery();
        self.append(ExecutionEvent::HumanMessage {
            step: step.clone(),
            agent: agent.to_owned(),
            id: message_id.clone(),
            text: message.text.clone(),
            attachments: attachments.clone(),
            delivery,
            by: by.clone(),
        })?;
        message.text = messages::for_agent(&by, message.text);
        let sent = InboxMessage {
            id: message_id.clone(),
            message,
        };
        if live.inbox.send(sent).is_err() {
            self.append(ExecutionEvent::AgentError {
                step,
                agent: agent.to_owned(),
                message: "the session ended before the message was delivered".to_owned(),
            })?;
            return Err(EngineError::AgentNotRunning(agent.to_owned()));
        }
        Ok(SentMessage {
            id: message_id,
            delivery,
            attachments,
        })
    }
}
