//! What the human does with one running agent of an execution (§6 "Mode chat"): write to it,
//! change or take back what waits, stop its turn, change its settings.
//!
//! A message is checked, its images are written to the execution's `attachments/` folder, it
//! is journaled as `HumanMessage`, then left in the agent's [`Mailbox`] (see `agent::turn`,
//! which delivers it mid-turn or at the turn end depending on the harness).

use std::sync::Arc;

use honeypot_core::{
    Actor, ExecutionEvent, ExecutionId, MessageDelivery, SessionSettings, SettingsChange, StepId,
};
use honeypot_harness::{MidTurn, UserMessage};

use super::Engine;
use super::ctx::ExecutionCtx;
use crate::error::EngineError;
use crate::mailbox::{InboxMessage, Mailbox};
use crate::messages::{self, Sending, SentMessage, SessionInfo};
use crate::tools::{AgentId, AgentStatus};
use crate::turns::{check_change, wanted};

impl Engine {
    /// Sends a message from the human to `agent` (its id, `dev-1`) of a live execution.
    /// Fails when the agent has no session (queued or finished).
    pub fn send_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: UserMessage,
        sending: impl Into<Sending>,
    ) -> Result<SentMessage, EngineError> {
        self.live(execution)?
            .send_human_message(agent, message, Actor::Human, sending.into())
    }

    /// A message whose reception matters: `id` is chosen by the caller, who wrote it down first.
    /// It goes at the same moment as another one, but it can be changed or taken back until the
    /// agent has it, and `HumanMessageDelivered` always says when that was.
    pub fn send_tracked_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        id: String,
        text: String,
    ) -> Result<SentMessage, EngineError> {
        let sending = Sending {
            hold: false,
            id: Some(id),
        };
        self.live(execution)?
            .send_as(agent, text.into(), Actor::Human, sending, true)
    }

    /// The same, from the concierge of the task. The agent is told who writes.
    pub fn send_concierge_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        text: String,
    ) -> Result<SentMessage, EngineError> {
        self.live(execution)?
            .send_human_message(agent, text.into(), Actor::Concierge, false.into())
    }

    /// Changes the text of a message the agent has not read yet.
    /// [`EngineError::MessageDelivered`]: too late.
    pub fn edit_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: &str,
        text: String,
    ) -> Result<(), EngineError> {
        let ctx = self.live(execution)?;
        let (step, inbox) = ctx.writable(agent)?;
        inbox.edit(message, text.clone(), || {
            ctx.append(ExecutionEvent::HumanMessageEdited {
                step,
                agent: agent.to_owned(),
                message: message.to_owned(),
                text,
            })
        })
    }

    /// Takes back a message the agent has not read yet.
    pub fn remove_message(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: &str,
    ) -> Result<(), EngineError> {
        let ctx = self.live(execution)?;
        let (step, inbox) = ctx.writable(agent)?;
        inbox.remove(message, || {
            ctx.append(ExecutionEvent::HumanMessageRemoved {
                step,
                agent: agent.to_owned(),
                message: message.to_owned(),
            })
        })
    }

    /// Stops the running turn and delivers this waiting message at once.
    pub fn send_message_now(
        &self,
        execution: &ExecutionId,
        agent: &str,
        message: &str,
    ) -> Result<(), EngineError> {
        let ctx = self.live(execution)?;
        let (_, inbox) = ctx.writable(agent)?;
        if inbox.turn_runs() {
            ctx.stoppable(agent)?;
        }
        inbox.send_now(message)
    }

    /// Stops the running turn of `agent`, which then waits for a message: its session and
    /// the messages not delivered yet are kept.
    pub fn stop_turn(&self, execution: &ExecutionId, agent: &str) -> Result<(), EngineError> {
        let ctx = self.live(execution)?;
        let (_, inbox) = ctx.writable(agent)?;
        ctx.stoppable(agent)?;
        inbox.stop_turn()
    }

    /// Changes the access mode, the model or the effort of a live agent. The model and the
    /// effort apply at once when the harness can, or from the next turn. For an agent that does
    /// not work, see [`Engine::change_settings_at_rest`].
    pub fn change_settings(
        &self,
        execution: &ExecutionId,
        agent: &str,
        change: &SettingsChange,
    ) -> Result<SessionSettings, EngineError> {
        self.live(execution)?.change_settings(agent, change)
    }

    /// Whether the rules of `agent` give it full access, while its execution runs. Known
    /// between two sessions too (it waits for a message, an answer…).
    pub fn has_full_access(&self, execution: &ExecutionId, agent: &str) -> bool {
        self.services
            .execution(execution)
            .is_some_and(|ctx| ctx.has_full_access(&AgentId::from(agent)))
    }

    /// The live session of `agent`, if it has one now.
    pub fn agent_session(&self, execution: &ExecutionId, agent: &str) -> Option<SessionInfo> {
        let ctx = self.services.execution(execution)?;
        let id = AgentId::from(agent.to_owned());
        let harness = ctx.with_agent(&id, |e| e.harness).flatten();
        let account = harness.and_then(|harness| ctx.account(harness).named);
        ctx.with_agent(&id, |e| {
            let live = e.live?;
            let runs = wanted(&e.settings, &e.defaults);
            Some(SessionInfo {
                busy: e.inbox.turn_runs(),
                accepts_images: live.accepts_images,
                queues_mid_turn: live.mid_turn == MidTurn::Queue,
                controls: e.controls,
                settings: e.settings.clone(),
                model: runs.model,
                effort: runs.effort,
                context: e.context.now(),
                signed_out: e.info.status == AgentStatus::WaitingSignIn,
                account,
                out_of_credit: e.out_of_credit,
            })
        })
        .flatten()
    }
}

impl ExecutionCtx {
    /// The step and the mailbox of an agent with a session.
    fn writable(&self, agent: &str) -> Result<(StepId, Arc<Mailbox>), EngineError> {
        self.with_agent(&AgentId::from(agent), |e| {
            e.live
                .is_some()
                .then(|| (e.info.step.clone(), Arc::clone(&e.inbox)))
        })
        .ok_or_else(|| EngineError::UnknownAgent(agent.to_owned()))?
        .ok_or_else(|| EngineError::AgentNotRunning(agent.to_owned()))
    }

    fn stoppable(&self, agent: &str) -> Result<(), EngineError> {
        match self.with_agent(&AgentId::from(agent), |e| e.controls.stop_turn) {
            Some(true) => Ok(()),
            _ => Err(EngineError::NotSupported("stop a turn")),
        }
    }

    pub fn send_human_message(
        &self,
        agent: &str,
        message: UserMessage,
        by: Actor,
        sending: Sending,
    ) -> Result<SentMessage, EngineError> {
        self.send_as(agent, message, by, sending, false)
    }

    /// `tracked`: the exact reception of the message is journaled.
    fn send_as(
        &self,
        agent: &str,
        message: UserMessage,
        by: Actor,
        sending: Sending,
        tracked: bool,
    ) -> Result<SentMessage, EngineError> {
        let (step, inbox) = self.writable(agent)?;
        let live = self
            .with_agent(&AgentId::from(agent), |e| e.live)
            .flatten()
            .ok_or_else(|| EngineError::AgentNotRunning(agent.to_owned()))?;
        messages::validate(&message, live.accepts_images)?;
        let (delivery, hold) = live.delivery(&inbox, sending.hold);
        // One the harness cannot take now waits like any other.
        let at_once = tracked && delivery == MessageDelivery::Immediate;
        let delivery = match at_once {
            true => MessageDelivery::NextTurn,
            false => delivery,
        };
        let again = (sending.id.as_ref())
            .is_some_and(|id| self.journal.with_state(|s| s.sent.contains(id)));
        let id = sending.id.unwrap_or_else(messages::new_message_id);
        let dir = self.folder.run_attachments(&self.id);
        let attachments = messages::store_attachments(&dir, &id, &message.images)?;
        let event = ExecutionEvent::HumanMessage {
            step,
            agent: agent.to_owned(),
            id: id.clone(),
            text: message.text.clone(),
            attachments: attachments.clone(),
            delivery,
            by: by.clone(),
        };
        let sent = InboxMessage {
            id: id.clone(),
            message,
            attachments: attachments.clone(),
            by,
            delivery,
            hold,
            tracked: at_once,
        };
        match again {
            true => inbox.push_again(sent)?,
            false => inbox.push(sent, || self.append(event))?,
        }
        Ok(SentMessage {
            id,
            delivery,
            attachments,
        })
    }

    fn change_settings(
        &self,
        agent: &str,
        change: &SettingsChange,
    ) -> Result<SessionSettings, EngineError> {
        let id = AgentId::from(agent);
        let (step, live, controls, before, inbox) = self
            .with_agent(&id, |e| {
                (
                    e.info.step.clone(),
                    e.info.status.is_live(),
                    e.controls,
                    e.settings.clone(),
                    Arc::clone(&e.inbox),
                )
            })
            .ok_or_else(|| EngineError::UnknownAgent(agent.to_owned()))?;
        if !live {
            return Err(EngineError::AgentNotRunning(agent.to_owned()));
        }
        check_change(change, controls)?;
        let settings = before.with(change);
        if settings == before {
            return Ok(settings);
        }
        // Journal first: a mode must never be wider than what the journal says.
        self.append(ExecutionEvent::AgentSettingsChanged {
            step,
            agent: agent.to_owned(),
            settings: settings.clone(),
        })?;
        self.with_agent(&id, |e| e.settings = settings.clone());
        if settings.mode != before.mode {
            self.settle_asked(&id);
        }
        inbox.nudge();
        Ok(settings)
    }
}

impl messages::LiveSession {
    /// How a message sent now arrives, and whether it waits for the end of a turn because
    /// the human wants it so.
    pub fn delivery(self, inbox: &Mailbox, hold: bool) -> (MessageDelivery, bool) {
        let turn = inbox.turn_runs();
        let at_once = turn && !hold && !inbox.is_stop_asked() && self.mid_turn == MidTurn::Deliver;
        let delivery = if at_once {
            MessageDelivery::Immediate
        } else {
            MessageDelivery::NextTurn
        };
        (delivery, hold && turn)
    }
}
