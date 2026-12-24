//! What the human does with a chat besides writing to it: change, take back or hurry a
//! message that waits, stop the turn, change the settings. The first and the last also work
//! on a chat that does not run: its journal keeps them for its next session.

use std::sync::Arc;

use honeypot_core::projection::AccountsInUse;
use honeypot_core::{
    ChatId, ExecutionEvent, HarnessKind, ProjectId, SessionControls, SessionSettings,
    SettingsChange, projection,
};
use honeypot_harness::UserMessage;
use honeypot_store::EventLog;

use crate::error::EngineError;
use crate::execution::Engine;
use crate::sync::lock;
use crate::turns::check_change;
use crate::unread::Sent;

use super::{CHAT_AGENT, ChatCtx, ChatEvent, ChatSpec, step};

/// The journal of a chat that does not run.
pub(super) struct Closed<'a> {
    engine: &'a Engine,
    project: &'a ProjectId,
    chat: &'a ChatId,
    log: EventLog<ExecutionEvent>,
    sent: Sent,
    settings: SessionSettings,
    pub(super) accounts: AccountsInUse,
}

impl Closed<'_> {
    pub(super) fn append(&mut self, event: ExecutionEvent) -> Result<(), EngineError> {
        let envelope = self.log.append(event)?;
        let _ = self.engine.services.chats.events.send(ChatEvent {
            project: self.project.clone(),
            chat: self.chat.clone(),
            envelope,
        });
        Ok(())
    }

    fn waits(&self, message: &str) -> Result<(), EngineError> {
        if self.sent.waits(message) {
            Ok(())
        } else {
            Err(EngineError::MessageDelivered(message.to_owned()))
        }
    }
}

impl Engine {
    /// Opens the journal of a chat nobody runs, which has messages (`starting` must be held).
    fn closed_chat<'a>(
        &'a self,
        project: &'a ProjectId,
        chat: &'a ChatId,
    ) -> Result<Closed<'a>, EngineError> {
        if !self.services.layout.chat_events(project, chat).exists() {
            return Err(EngineError::UnknownChat(chat.clone()));
        }
        self.open_closed_chat(project, chat)
    }

    /// The same, creating the journal of a chat nobody wrote to yet.
    pub(super) fn open_closed_chat<'a>(
        &'a self,
        project: &'a ProjectId,
        chat: &'a ChatId,
    ) -> Result<Closed<'a>, EngineError> {
        let (log, events) = EventLog::open(self.services.layout.chat_events(project, chat))?;
        Ok(Closed {
            engine: self,
            project,
            chat,
            log,
            sent: Sent::of(&events, CHAT_AGENT),
            settings: projection::agent_settings(&events, CHAT_AGENT),
            accounts: AccountsInUse::of(&events),
        })
    }

    fn running_chat(&self, chat: &ChatId) -> Result<Arc<ChatCtx>, EngineError> {
        self.services
            .chats
            .get(chat)
            .ok_or_else(|| EngineError::AgentNotRunning(CHAT_AGENT.to_owned()))
    }

    /// Changes the text of a message the chat agent has not read yet.
    pub async fn edit_chat_message(
        &self,
        project: &ProjectId,
        chat: &ChatId,
        message: &str,
        text: String,
    ) -> Result<(), EngineError> {
        let event = ExecutionEvent::HumanMessageEdited {
            step: step(),
            agent: CHAT_AGENT.to_owned(),
            message: message.to_owned(),
            text: text.clone(),
        };
        let _starting = self.services.chats.starting.lock().await;
        if let Some(ctx) = self.services.chats.open(chat).await {
            return ctx.inbox.edit(message, text, || ctx.append(event));
        }
        let mut closed = self.closed_chat(project, chat)?;
        closed.waits(message)?;
        crate::messages::validate(&UserMessage::text(text), true)?;
        closed.append(event)
    }

    /// Takes back a message the chat agent has not read yet.
    pub async fn remove_chat_message(
        &self,
        project: &ProjectId,
        chat: &ChatId,
        message: &str,
    ) -> Result<(), EngineError> {
        let event = ExecutionEvent::HumanMessageRemoved {
            step: step(),
            agent: CHAT_AGENT.to_owned(),
            message: message.to_owned(),
        };
        let _starting = self.services.chats.starting.lock().await;
        if let Some(ctx) = self.services.chats.open(chat).await {
            return ctx.inbox.remove(message, || ctx.append(event));
        }
        let mut closed = self.closed_chat(project, chat)?;
        closed.waits(message)?;
        closed.append(event)
    }

    /// Stops the running turn of a chat and delivers this waiting message at once. Starts
    /// the chat when it does not run.
    pub async fn send_chat_message_now(
        &self,
        spec: ChatSpec,
        message: &str,
    ) -> Result<(), EngineError> {
        if self.services.chats.get(&spec.chat).is_none() {
            // Not worth a session.
            let _starting = self.services.chats.starting.lock().await;
            if self.services.chats.get(&spec.chat).is_none() {
                self.closed_chat(&spec.project, &spec.chat)?
                    .waits(message)?;
            }
        }
        let ctx = self.open_chat(spec).await?;
        if ctx.inbox.turn_runs() && !ctx.controls.stop_turn {
            return Err(EngineError::NotSupported("stop a turn"));
        }
        ctx.inbox.send_now(message)
    }

    /// Stops the running turn of a chat; its session goes on.
    pub fn stop_chat_turn(&self, chat: &ChatId) -> Result<(), EngineError> {
        let ctx = self.running_chat(chat)?;
        if !ctx.controls.stop_turn {
            return Err(EngineError::NotSupported("stop a turn"));
        }
        ctx.inbox.stop_turn()
    }

    /// Changes the access mode, the model or the effort of a chat.
    pub async fn change_chat_settings(
        &self,
        spec: &ChatSpec,
        change: &SettingsChange,
    ) -> Result<SessionSettings, EngineError> {
        check_change(change, self.controls(spec.agent.harness))?;
        let changed = |settings: &SessionSettings| ExecutionEvent::AgentSettingsChanged {
            step: step(),
            agent: CHAT_AGENT.to_owned(),
            settings: settings.clone(),
        };
        let _starting = self.services.chats.starting.lock().await;
        if let Some(ctx) = self.services.chats.open(&spec.chat).await {
            let before = lock(&ctx.state).settings.clone();
            let settings = before.with(change);
            if settings != before {
                ctx.append(changed(&settings))?;
                lock(&ctx.state).settings = settings.clone();
                ctx.inbox.nudge();
            }
            return Ok(settings);
        }
        let mut closed = self.open_closed_chat(&spec.project, &spec.chat)?;
        let settings = closed.settings.with(change);
        if settings != closed.settings {
            closed.append(changed(&settings))?;
        }
        Ok(settings)
    }

    /// Starts a chat again when a signed-out harness had left a message without an answer.
    /// Returns whether it did.
    pub async fn resume_signed_out_chat(&self, spec: ChatSpec) -> Result<bool, EngineError> {
        let path = self.services.layout.chat_events(&spec.project, &spec.chat);
        if !path.exists() || self.services.chats.get(&spec.chat).is_some() {
            return Ok(false);
        }
        let events = honeypot_store::read_from::<ExecutionEvent>(&path, 0)?;
        if projection::unanswered(&events, CHAT_AGENT).is_none() {
            return Ok(false);
        }
        self.open_chat(spec).await.map(|_| true)
    }

    /// What the harness `kind` lets the human do with its sessions.
    pub fn controls(&self, kind: HarnessKind) -> SessionControls {
        self.services
            .harnesses
            .get(kind)
            .map(|h| h.controls())
            .unwrap_or_default()
    }
}
