//! The turns of a chat session: delivers the human's messages and journals the harness
//! events.

use honeypot_core::{
    BackgroundCommandChanged, ExecutionEvent, MessageDelivery, PermissionDecision, ReplySuggested,
};
use honeypot_harness::{HarnessEvent, HarnessSession, LiveSettings, MidTurn, TokenUsage};
use tokio::time::Instant;

use crate::error::EngineError;
use crate::execution::agent::{STOP_TURN_LIMIT, until};
use crate::mailbox::InboxMessage;
use crate::messages::{self, journal_result, store_pictures};
use crate::scheduler::QuotaKey;
use crate::sync::lock;
use crate::turns::{Asked, Outgoing, difference, wanted};

use super::{CHAT_AGENT, ChatCtx, step};

/// How a session of a chat ended.
pub(super) enum End {
    /// Stopped by the human, or failed (the journal says why).
    Over,
    /// The next turn needs another process.
    Reopen(Outgoing),
    /// The harness is signed out; what had no answer.
    SignedOut(Outgoing),
    /// Nothing is left of the account; what to go on with.
    Exhausted(Outgoing),
    /// The conversation did not follow to the account; what a new session has to answer.
    Lost(Outgoing),
}

/// What a session of a chat starts with.
pub(super) struct SessionStart<'a> {
    pub applied: LiveSettings,
    pub account: &'a QuotaKey,
    /// Its conversation comes from another account.
    pub carried: bool,
    /// To tell it before anything else.
    pub note: Option<Outgoing>,
    pub opening: Option<Outgoing>,
}

struct Player<'a> {
    ctx: &'a ChatCtx,
    session: &'a mut dyn HarnessSession,
    session_id: &'a mut Option<String>,
    /// The account it works under.
    account: &'a QuotaKey,
    /// Its conversation comes from another account, and it said nothing yet.
    carried: bool,
    asked: Asked,
    /// It said or did something in the running turn.
    turn_heard: bool,
    /// Model and effort the session runs with.
    applied: LiveSettings,
    /// The settings only apply to a new process.
    reopen: bool,
    /// The human stopped the turn: when to stop waiting for its end.
    stopping: Option<Instant>,
    /// What the agent never read, to say before the next message.
    carry: Option<Outgoing>,
    /// The turn just ended: the harness may still propose an answer to it.
    listens: bool,
}

/// What a session says, during a turn or after it.
enum Heard {
    Event(Option<HarnessEvent>),
    Suggestion(Option<String>),
}

async fn hear(session: &mut dyn HarnessSession, busy: bool) -> Heard {
    if busy {
        Heard::Event(session.next_event().await)
    } else {
        Heard::Suggestion(session.reply_suggestion().await)
    }
}

pub(super) async fn play(
    ctx: &ChatCtx,
    session: &mut dyn HarnessSession,
    session_id: &mut Option<String>,
    start: SessionStart<'_>,
) -> Result<End, EngineError> {
    let mut player = Player {
        ctx,
        session,
        session_id,
        account: start.account,
        carried: start.carried,
        asked: Asked::default(),
        turn_heard: false,
        applied: start.applied,
        reopen: false,
        stopping: None,
        carry: start.note,
        listens: false,
    };
    let mut end = match start.opening {
        Some(opening) => player.next(opening).await?,
        None => None,
    };
    let _over = ctx.typing.until_over(ctx.spec.chat.as_str(), CHAT_AGENT);
    loop {
        if let Some(end) = end {
            player.flush_context()?;
            return Ok(end);
        }
        end = player.step().await?;
    }
}

impl Player<'_> {
    async fn step(&mut self) -> Result<Option<End>, EngineError> {
        let ctx = self.ctx;
        if !ctx.inbox.turn_runs() && ctx.inbox.is_called() {
            let humans = ctx.inbox.take_call();
            if !humans.is_empty() {
                return self.next(Outgoing::humans(humans)).await;
            }
        }
        let busy = ctx.inbox.turn_runs();
        tokio::select! {
            biased;
            () = ctx.stop.notified() => Ok(Some(End::Over)),
            () = ctx.inbox.news() => self.on_news().await,
            heard = hear(self.session, busy), if busy || self.listens => match heard {
                Heard::Event(Some(event)) => {
                    let over = crate::typing::ends_message(&event);
                    let end = self.on_event(event).await;
                    if over {
                        ctx.typing.clear(ctx.spec.chat.as_str(), CHAT_AGENT);
                    }
                    end
                }
                Heard::Suggestion(text) => self.suggested(text),
                Heard::Event(None) => self.gone("the chat session ended during the turn".to_owned()),
            },
            () = until(self.stopping) => {
                tracing::warn!(chat = %ctx.spec.chat, "the turn does not stop: stopping the session");
                self.stopped(self.unread())?;
                Ok(Some(End::Over))
            }
        }
    }

    fn suggested(&mut self, text: Option<String>) -> Result<Option<End>, EngineError> {
        self.listens = false;
        if let Some(text) = text {
            self.ctx
                .append(ExecutionEvent::ReplySuggested(ReplySuggested {
                    step: step(),
                    agent: CHAT_AGENT.to_owned(),
                    text,
                }))?;
        }
        Ok(None)
    }

    /// How many messages the process leaves unread. A session nobody can resume leaves all.
    fn unread(&self) -> usize {
        if self.session_id.is_none() {
            usize::MAX
        } else {
            self.session.unread()
        }
    }

    /// The human wrote, stopped the turn or changed the settings.
    async fn on_news(&mut self) -> Result<Option<End>, EngineError> {
        if !self.ctx.inbox.turn_runs() {
            return Ok(None);
        }
        if self.ctx.inbox.is_stop_asked() && self.stopping.is_none() {
            self.stopping = Some(Instant::now() + STOP_TURN_LIMIT);
            if let Err(e) = self.session.interrupt().await {
                tracing::warn!(chat = %self.ctx.spec.chat, error = %e, "cannot interrupt: stopping the session");
                self.stopped(self.unread())?;
                return Ok(Some(End::Over));
            }
            self.ctx.withdraw_requests();
        }
        self.apply_settings().await?;
        if self.session.mid_turn() == MidTurn::Deliver {
            for message in self.ctx.inbox.take_mid_turn() {
                self.deliver(message).await?;
            }
        }
        Ok(None)
    }

    /// Gives a human message to the running turn.
    async fn deliver(&mut self, message: InboxMessage) -> Result<(), EngineError> {
        let id = message.id.clone();
        let announced = message.delivery == MessageDelivery::Immediate;
        let sent = Outgoing::humans(vec![message]);
        if let Err(e) = self.session.send(sent.message()).await {
            self.ctx.error(format!("cannot deliver message {id}: {e}"));
            return Ok(());
        }
        self.asked.push(sent);
        if announced {
            Ok(())
        } else {
            self.ctx.delivered(id)
        }
    }

    /// Changes the model and effort of the session, when it takes them.
    async fn apply_settings(&mut self) -> Result<(), EngineError> {
        let wanted = wanted(&lock(&self.ctx.state).settings, &self.ctx.defaults);
        let Some(change) = difference(&self.applied, &wanted) else {
            return Ok(());
        };
        if !self.reopen
            && let Err(e) = self.session.configure(change.clone()).await
        {
            tracing::debug!(chat = %self.ctx.spec.chat, error = %e, "the settings need a new process");
            self.reopen = true;
        }
        self.applied = wanted;
        if !self.reopen && change.model.is_some() {
            let context = lock(&self.ctx.state).context.change_model(change.model);
            self.ctx.journal_context(context)?;
        }
        Ok(())
    }

    /// Starts a turn, in this process when it can.
    async fn next(&mut self, next: Outgoing) -> Result<Option<End>, EngineError> {
        self.apply_settings().await?;
        if self
            .ctx
            .chosen()
            .is_some_and(|chosen| chosen != *self.account)
        {
            self.reopen = true;
        }
        let next = next.after(self.carry.take());
        if !self.reopen {
            match self.session.send(next.message()).await {
                Ok(()) => {
                    for message in &next.humans {
                        self.ctx.delivered(message.id.clone())?;
                    }
                    self.asked.push(next);
                    self.turn_heard = false;
                    self.listens = false;
                    self.ctx.inbox.begin_turn();
                    // What came while nothing ran may go to this turn.
                    self.ctx.inbox.nudge();
                    return Ok(None);
                }
                Err(_) if self.carried => return Ok(Some(End::Lost(next))),
                Err(e) => {
                    for message in &next.humans {
                        self.ctx
                            .error(format!("cannot deliver message {}: {e}", message.id));
                    }
                    return Ok(Some(End::Over));
                }
            }
        }
        // Without a session id nothing was said yet: a new session does as well.
        Ok(Some(End::Reopen(next)))
    }

    /// The turn ended because the human wanted it.
    fn stopped(&mut self, unread: usize) -> Result<(), EngineError> {
        self.stopping = None;
        self.ctx.inbox.end_turn();
        self.ctx.withdraw_requests();
        let (humans, rest) = self.asked.take_unread(unread);
        self.carry = rest;
        self.flush_context()?;
        self.ctx.append(ExecutionEvent::AgentTurnStopped {
            step: step(),
            agent: CHAT_AGENT.to_owned(),
            waiting: self.ctx.inbox.hold_unread(humans),
        })
    }

    /// The process or its turn is gone: what the human wanted, or a failure.
    fn gone(&mut self, reason: String) -> Result<Option<End>, EngineError> {
        if self.stopping.is_some() {
            self.stopped(self.unread())?;
        } else if self.carried {
            tracing::warn!(chat = %self.ctx.spec.chat, reason, "the conversation did not follow");
            return Ok(Some(End::Lost(self.asked.take_all().unwrap_or_default())));
        } else {
            self.ctx.error(reason);
        }
        Ok(Some(End::Over))
    }

    fn flush_context(&mut self) -> Result<(), EngineError> {
        let context = lock(&self.ctx.state).context.flush();
        self.ctx.journal_context(context)
    }

    async fn on_event(&mut self, event: HarnessEvent) -> Result<Option<End>, EngineError> {
        let ctx = self.ctx;
        let agent = CHAT_AGENT.to_owned();
        if matches!(
            event,
            HarnessEvent::Message { .. }
                | HarnessEvent::Image { .. }
                | HarnessEvent::ToolCall { .. }
                | HarnessEvent::TurnCompleted { .. }
        ) {
            self.turn_heard = true;
            self.carried = false;
        }
        match event {
            HarnessEvent::SessionStarted { session_id: id } => {
                if self.session_id.as_ref() != Some(&id) {
                    ctx.append(ExecutionEvent::HarnessSessionId {
                        step: step(),
                        agent,
                        session_id: id.clone(),
                    })?;
                    *self.session_id = Some(id);
                }
            }
            HarnessEvent::MessageDelta { text } => {
                let (chat, project) = (&ctx.spec.chat, &ctx.spec.project);
                let last = || lock(&ctx.log).next_seq().saturating_sub(1);
                if (ctx.typing.add(chat.as_str(), &agent, &text, last)).is_some() {
                    let _ = ctx.typed.send((project.clone(), chat.clone()));
                }
            }
            HarnessEvent::Plan { .. } => {}
            HarnessEvent::Message { text } => ctx.append(ExecutionEvent::AgentMessage {
                step: step(),
                agent,
                text,
            })?,
            HarnessEvent::ToolCall { id, name, input } => ctx.append(ExecutionEvent::ToolCall {
                step: step(),
                agent,
                tool: name,
                input,
                call_id: (!id.is_empty()).then_some(id),
            })?,
            HarnessEvent::ToolResult {
                id,
                output,
                is_error,
            } => {
                let (output, attachments) = journal_result(&ctx.attachments, output);
                ctx.append(ExecutionEvent::ToolResult {
                    step: step(),
                    agent,
                    call_id: id,
                    output,
                    is_error,
                    attachments,
                })?;
            }
            HarnessEvent::Image { image } => {
                let attachments = store_pictures(&ctx.attachments, &[image]);
                if !attachments.is_empty() {
                    ctx.append(ExecutionEvent::AgentImages {
                        step: step(),
                        agent,
                        attachments,
                    })?;
                }
            }
            HarnessEvent::PermissionRequested {
                request_id,
                tool,
                input,
            } => return self.permission(&request_id, &tool, input).await,
            HarnessEvent::ContextUse { context } => {
                let context = lock(&ctx.state).context.report(context);
                ctx.journal_context(context)?;
            }
            HarnessEvent::Compacted {
                tokens_before,
                tokens_after,
            } => {
                lock(&ctx.state).context.compacted(tokens_after);
                ctx.append(ExecutionEvent::ConversationCompacted {
                    step: step(),
                    agent,
                    tokens_before,
                    tokens_after,
                })?;
            }
            HarnessEvent::BackgroundCommand(command) => {
                ctx.append(ExecutionEvent::BackgroundCommandChanged(
                    BackgroundCommandChanged {
                        step: step(),
                        agent,
                        command,
                    },
                ))?;
            }
            HarnessEvent::OnlyForGood { tool } => ctx.error(messages::only_for_good(&tool)),
            HarnessEvent::SettingsRefused { message } => {
                tracing::debug!(chat = %ctx.spec.chat, message, "the settings need a new process");
                self.reopen = true;
            }
            HarnessEvent::TurnStopped { unread } => self.stopped(unread)?,
            HarnessEvent::TurnCompleted { usage } => {
                if ctx.inbox.end_turn() || self.stopping.is_some() {
                    self.stopped(0)?;
                    return Ok(None);
                }
                self.asked.clear();
                self.flush_context()?;
                ctx.append(ExecutionEvent::AgentTurnCompleted {
                    step: step(),
                    agent,
                    usage: usage.and_then(TokenUsage::counted),
                })?;
                self.listens = true;
                let waiting = ctx.inbox.take_next();
                if !waiting.is_empty() {
                    return self.next(Outgoing::humans(waiting)).await;
                }
            }
            HarnessEvent::SignedOut { message } => {
                if ctx.inbox.is_stop_asked() {
                    self.stopped(0)?;
                    return Ok(None);
                }
                tracing::info!(chat = %ctx.spec.chat, message, "the harness is signed out");
                ctx.withdraw_requests();
                let unanswered = self.asked.take_all().unwrap_or_default();
                return Ok(Some(End::SignedOut(unanswered)));
            }
            HarnessEvent::Limits { report } => {
                if let Some(host) = &ctx.accounts {
                    host.limits_read(self.account, report);
                }
            }
            HarnessEvent::QuotaExhausted { .. } => {
                if ctx.inbox.is_stop_asked() {
                    self.stopped(0)?;
                    return Ok(None);
                }
                ctx.withdraw_requests();
                let unread = self.unread();
                let unanswered = self.asked.take_cut(self.turn_heard, unread);
                return Ok(Some(End::Exhausted(unanswered)));
            }
            HarnessEvent::Error { message } => return self.gone(message),
            HarnessEvent::Exited { code } => {
                return self.gone(format!(
                    "the harness exited during the turn (code {code:?})"
                ));
            }
        }
        Ok(None)
    }

    async fn permission(
        &mut self,
        request_id: &str,
        tool: &str,
        input: serde_json::Value,
    ) -> Result<Option<End>, EngineError> {
        let decision = if self.stopping.is_some() {
            PermissionDecision::Deny
        } else {
            tokio::select! {
                biased;
                () = self.ctx.stop.notified() => return Ok(Some(End::Over)),
                () = self.ctx.inbox.stop_asked() => return self.on_news().await,
                decision = self.ctx.ask_permission(tool, input) => decision?,
            }
        };
        let decision = match decision {
            PermissionDecision::AllowOnce
            | PermissionDecision::AllowAlwaysProject
            | PermissionDecision::AllowAlwaysAgent => honeypot_harness::PermissionDecision::Allow,
            PermissionDecision::Deny => honeypot_harness::PermissionDecision::Deny,
        };
        match self.session.answer_permission(request_id, decision).await {
            Ok(()) => Ok(None),
            Err(e) => self.gone(format!("cannot answer the permission: {e}")),
        }
    }
}
