//! The turns of a session: the events of the harness, until the session ends.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use honeypot_core::{
    BackgroundCommandChanged, ExecutionEvent, HumanAnswer, MessageDelivery, PermissionDecision,
};
use honeypot_harness::{HarnessEvent, HarnessSession, LiveSettings, MidTurn, TokenUsage};
use honeypot_trace::TurnEnd;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::error::EngineError;
use crate::events::EngineEvent;
use crate::mailbox::{InboxMessage, Mailbox};
use crate::messages::{self, journal_result, store_pictures};
use crate::scheduler::{QuotaKey, WaitReason};
use crate::sync::lock;
use crate::tools::{AgentStatus, ToolError, ToolRequest, engine_tool_name};
use crate::turns::{Asked, Outgoing, difference};

use crate::execution::ctx::{ExecutionCtx, ParkedRequest};
use crate::execution::planned;

use super::idle::{Sleep, called, next_turn, sleep_until_news};
use super::opening::Opening;
use super::reminders::LateMail;
use super::silence::Silence;
use super::traced::Probe;
use super::{AgentRun, Attempt};

/// A harness that does not stop its turn within this time is stopped with it; its session is
/// resumed for the next message.
pub(crate) const STOP_TURN_LIMIT: Duration = Duration::from_secs(10);

/// Why the requests of an agent are withdrawn when the human stops its turn.
pub(crate) const TURN_STOPPED: &str = "the turn was stopped";

/// Why they are when its harness is signed out: the calls that wait end with the process.
const SIGNED_OUT: &str = "the harness is signed out";

/// Why they are when nothing is left of its account.
const OUT_OF_CREDIT: &str = "nothing is left of the account";

/// How one session ended.
pub(super) enum Turn {
    End(Attempt),
    /// Its agents work for longer than the scheduler's long-wait delay: its process is
    /// stopped, and its session resumed when there is something to tell it.
    Asleep {
        session: String,
        last_message: Option<String>,
    },
    /// The agent waited on the human for longer than the scheduler's long-wait
    /// delay: its process is stopped and its session resumed once answered.
    Parked {
        session: String,
        parked: Vec<ParkedRequest>,
        /// Senders of the agent's pending calls, kept alive until the process
        /// is stopped (see [`ExecutionCtx::park_human_requests`]).
        previous: Vec<oneshot::Sender<HumanAnswer>>,
        last_message: Option<String>,
    },
    /// The human stopped the turn and has said nothing for that long, or the process had to
    /// be stopped with the turn. The next message resumes the session.
    Stopped {
        session: Option<String>,
        /// What the agent never read, to say before the next message.
        carry: Option<Outgoing>,
        last_message: Option<String>,
    },
    /// The harness is signed out: the session goes on after the sign-in, with what had no
    /// answer.
    SignedOut {
        session: Option<String>,
        unanswered: Outgoing,
        last_message: Option<String>,
    },
    /// Nothing is left of the account.
    Exhausted {
        session: Option<String>,
        /// To go on with in the same conversation.
        unanswered: Outgoing,
        /// The human messages of the cut turn.
        humans: Vec<InboxMessage>,
        last_message: Option<String>,
    },
    /// The next turn needs another process: new settings, another account, or the process is
    /// gone.
    Reopen {
        session: String,
        next: Outgoing,
        last_message: Option<String>,
    },
}

/// Resolves when the agent has been waiting on its own `ask_human` for longer
/// than the scheduler's long-wait delay (`SchedulerLimits::long_wait_after`).
async fn long_human_wait(ctx: &ExecutionCtx, run: &AgentRun) {
    loop {
        let delay = ctx.long_wait();
        let poll = delay.map_or(Duration::from_secs(1), |d| {
            (d / 4).clamp(Duration::from_millis(10), Duration::from_secs(1))
        });
        tokio::time::sleep(poll).await;
        if delay.is_none() {
            continue;
        }
        let Some(id) = run.slot.yielded_id() else {
            continue;
        };
        let long = ctx
            .services
            .scheduler
            .long_waits()
            .iter()
            .any(|w| w.id == id && w.reason == WaitReason::Human);
        if long && ctx.has_human_requests(&run.id) {
            return;
        }
    }
}

/// Resolves at `deadline`, if any.
pub(crate) async fn until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// Plays the turns of one session.
pub(super) struct Player<'a> {
    pub(super) ctx: &'a Arc<ExecutionCtx>,
    pub(super) run: &'a AgentRun,
    pub(super) session: &'a mut dyn HarnessSession,
    /// The account it works under.
    account: &'a QuotaKey,
    /// Its tool calls come through the event stream.
    pub(super) bridged: bool,
    inbox: Arc<Mailbox>,
    resume: Option<String>,
    /// Known by the harness of this session, once it told it.
    session_id: Option<String>,
    last_message: Option<String>,
    pub(super) asked: Asked,
    /// It said or did something in the running turn.
    turn_heard: bool,
    /// Model and effort the session runs with.
    applied: LiveSettings,
    /// The settings only apply to a new process.
    reopen: bool,
    /// The human stopped the turn: when to stop waiting for its end.
    pub(super) stopping: Option<Instant>,
    /// What the agent never read, to say before the next message.
    carry: Option<Outgoing>,
    /// What it did since it last said where it is.
    pub(super) silence: Silence,
    /// Until when a held reminder waits for a call of a HoneyPot tool.
    pub(super) held_until: Option<Instant>,
    pub(super) late_mail: Option<LateMail>,
    /// What the turn costs, for the performance traces.
    pub(super) probe: Probe<'a>,
}

pub(super) async fn play_turn(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    session: &mut dyn HarnessSession,
    bridged: bool,
    opening: Opening,
    applied: LiveSettings,
    account: &QuotaKey,
) -> Result<Turn, EngineError> {
    let mut player = Player {
        ctx,
        run,
        session,
        account,
        bridged,
        inbox: ctx.inbox_of(&run.id),
        resume: opening.resume,
        session_id: None,
        last_message: opening.last_message,
        asked: Asked::default(),
        turn_heard: false,
        applied,
        reopen: false,
        stopping: None,
        carry: None,
        silence: Silence::new(Instant::now()),
        held_until: None,
        late_mail: None,
        probe: Probe::new(ctx, run),
    };
    player.apply_access();
    // The harness can send its list again once this session starts.
    ctx.with_agent(&run.id, |entry| entry.follows_plan = false);
    player.start_request(&opening.outgoing)?;
    let message = opening.outgoing.message();
    if let Err(e) = player.session.send(message).await {
        player.asked.push(opening.outgoing);
        return Ok(player.failed(format!("cannot send the prompt: {e}")));
    }
    player.begin(opening.outgoing)?;
    let typing = &ctx.services.typing;
    let _over = typing.until_over(ctx.id.as_str(), &run.id.to_string());
    let turn = loop {
        if let Some(turn) = player.step().await? {
            break turn;
        }
    };
    player.probe.left(&turn);
    player.drop_reminder();
    player.inbox.end_turn();
    player.flush_context()?;
    Ok(turn)
}

impl Player<'_> {
    fn start_request(&mut self, outgoing: &Outgoing) -> Result<(), EngineError> {
        self.probe.begin(outgoing, self.applied.model.as_deref());
        if let Some(message) = outgoing.humans.last()
            && self.ctx.start_agent_request(&self.run.id, &message.id)?
        {
            self.silence.broken(Instant::now());
        }
        Ok(())
    }

    async fn step(&mut self) -> Result<Option<Turn>, EngineError> {
        // Only MCP sessions with a known id can be parked: their tool calls run
        // outside the event stream, and resuming needs the id.
        let parkable = self.parkable() && self.stopping.is_none();
        // Biased: a human message waiting is handed over before the next agent event, so
        // a harness that takes input mid-turn reads it in the running turn.
        tokio::select! {
            biased;
            () = self.inbox.news() => self.on_news().await,
            event = self.session.next_event() => match event {
                Some(event) => {
                    let over = crate::typing::ends_message(&event);
                    let turn = self.on_event(event).await;
                    if over {
                        self.typing_over();
                    }
                    turn
                }
                None => self.gone("the session ended before completing its turn".to_owned()).await,
            },
            () = until(self.held_until), if !self.silence.is_waiting() => {
                self.send_held().await.map(|()| None)
            }
            () = until(self.stopping) => {
                tracing::warn!(agent = %self.run.id, "the turn does not stop: stopping the session");
                self.stopped(self.unread(), false).await
            }
            () = long_human_wait(self.ctx, self.run), if parkable => {
                let (parked, previous) = self.ctx.park_human_requests(&self.run.id);
                match self.session_id.clone() {
                    Some(session) if !parked.is_empty() => {
                        // What the human wrote while it waited comes with the answers.
                        let (humans, _) = self.asked.take_unread(self.session.unread());
                        self.inbox.put_back(humans);
                        Ok(Some(Turn::Parked {
                            session,
                            parked,
                            previous,
                            last_message: self.last_message.take(),
                        }))
                    }
                    _ => Ok(None),
                }
            }
        }
    }

    fn typing_over(&self) {
        let typing = &self.ctx.services.typing;
        typing.clear(self.ctx.id.as_str(), &self.run.id.to_string());
    }

    fn parkable(&self) -> bool {
        !self.bridged && self.session_id.is_some()
    }

    /// How many messages the process leaves unread. A session nobody can resume leaves all.
    fn unread(&self) -> usize {
        if self.session_id.is_none() && self.resume.is_none() {
            usize::MAX
        } else {
            self.session.unread()
        }
    }

    /// The human wrote, stopped the turn or changed the settings.
    async fn on_news(&mut self) -> Result<Option<Turn>, EngineError> {
        if self.inbox.is_stop_asked() && self.stopping.is_none() {
            self.stopping = Some(Instant::now() + STOP_TURN_LIMIT);
            self.drop_reminder();
            if let Err(e) = self.session.interrupt().await {
                tracing::warn!(agent = %self.run.id, error = %e, "cannot interrupt: stopping the session");
                return self.stopped(self.unread(), false).await;
            }
            // What the agent waits for ends with its turn.
            self.ctx.withdraw_requests_of(&self.run.id, TURN_STOPPED)?;
        }
        self.apply_settings().await?;
        if self.session.mid_turn() == MidTurn::Deliver {
            for message in self.inbox.take_mid_turn() {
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
            return self.error(format!("cannot deliver message {id}: {e}"));
        }
        self.asked.push(sent);
        if announced {
            Ok(())
        } else {
            self.delivered(id)
        }
    }

    /// Changes the model and effort of the running session, when it takes them.
    async fn apply_settings(&mut self) -> Result<(), EngineError> {
        self.apply_access();
        let wanted = self.ctx.wanted_settings(&self.run.id);
        let Some(change) = difference(&self.applied, &wanted) else {
            return Ok(());
        };
        if !self.reopen
            && let Err(e) = self.session.configure(change.clone()).await
        {
            tracing::debug!(agent = %self.run.id, error = %e, "the settings need a new process");
            self.reopen = true;
        }
        self.applied = wanted;
        if !self.reopen && change.model.is_some() {
            let context = self
                .ctx
                .with_agent(&self.run.id, |e| e.context.change_model(change.model))
                .flatten();
            self.ctx.journal_context(self.run, context)?;
        }
        Ok(())
    }

    fn apply_access(&mut self) {
        if super::manages_codex_access(&self.run.agent, self.ctx.resolved.read_only) {
            self.session
                .set_codex_full_access(self.ctx.codex_full_access(&self.run.id));
        }
    }

    /// The message was sent: a turn runs.
    fn begin(&mut self, sent: Outgoing) -> Result<(), EngineError> {
        for message in &sent.humans {
            self.delivered(message.id.clone())?;
        }
        self.asked.push(sent);
        self.turn_heard = false;
        self.inbox.begin_turn();
        // What came while nothing ran may go to this turn.
        self.inbox.nudge();
        Ok(())
    }

    /// Starts the next turn, in this process when it can.
    async fn next(&mut self, next: Outgoing) -> Result<Option<Turn>, EngineError> {
        self.apply_settings().await?;
        if self.session_id.is_some() && self.ctx.account(self.account.harness).key != *self.account
        {
            self.reopen = true;
        }
        let next = next.after(self.carry.take());
        if !self.reopen {
            self.start_request(&next)?;
            match self.session.send(next.message()).await {
                Ok(()) => return self.begin(next).map(|()| None),
                Err(e) => {
                    tracing::debug!(agent = %self.run.id, error = %e, "the process is gone");
                    self.probe.not_begun();
                    if self.session_id.is_none() {
                        self.asked.push(next);
                        return Ok(Some(self.failed(format!("cannot start another turn: {e}"))));
                    }
                }
            }
        }
        match self.session_id.clone() {
            Some(session) => Ok(Some(Turn::Reopen {
                session,
                next,
                last_message: self.last_message.take(),
            })),
            None => Ok(Some(self.failed(
                "the new settings need a session that can be resumed".to_owned(),
            ))),
        }
    }

    /// The turn ended because the human wanted it. `alive`: the process can go on.
    async fn stopped(&mut self, unread: usize, alive: bool) -> Result<Option<Turn>, EngineError> {
        self.probe.end(TurnEnd::Stopped);
        self.stopping = None;
        self.drop_reminder();
        self.inbox.end_turn();
        self.ctx.withdraw_requests_of(&self.run.id, TURN_STOPPED)?;
        let (humans, rest) = self.asked.take_unread(unread);
        self.carry = rest;
        self.flush_context()?;
        self.ctx.append(ExecutionEvent::AgentTurnStopped {
            step: self.run.step.clone(),
            agent: self.run.id.to_string(),
            waiting: self.inbox.hold_unread(humans),
        })?;
        if self.run.epilogue && !self.inbox.has_messages() {
            // It was finished before the human wrote: it is again.
            return Ok(Some(Turn::End(Attempt::Completed(
                self.last_message.take(),
            ))));
        }
        if !alive {
            return Ok(Some(self.leave()));
        }
        let (ctx, run) = (self.ctx, self.run);
        let mut humans = self.inbox.take_call();
        while humans.is_empty() {
            ctx.set_agent_status(&run.id, AgentStatus::WaitingMessage);
            let limit = ctx.long_wait().filter(|_| self.parkable());
            tokio::select! {
                () = run.slot.wait(WaitReason::Human, called(ctx, &self.inbox)) => {}
                () = until(limit.map(|limit| Instant::now() + limit)) => return Ok(Some(self.leave())),
            }
            // The message may have been taken back meanwhile.
            humans = self.inbox.take_call();
        }
        ctx.wait_resumed().await;
        if run.slot.yielded_id().is_some() {
            // A tool cut by the stop had given the slot back.
            run.slot.wait(WaitReason::Human, async {}).await;
        }
        ctx.set_agent_status(&run.id, AgentStatus::Running);
        self.next(Outgoing::humans(humans)).await
    }

    fn leave(&mut self) -> Turn {
        Turn::Stopped {
            session: self.session_id.clone().or_else(|| self.resume.clone()),
            carry: self.carry.take(),
            last_message: self.last_message.take(),
        }
    }

    /// The process or its turn is gone: what the human wanted, or a failure.
    async fn gone(&mut self, reason: String) -> Result<Option<Turn>, EngineError> {
        if self.stopping.is_some() {
            self.stopped(self.unread(), false).await
        } else {
            Ok(Some(self.failed(reason)))
        }
    }

    fn failed(&mut self, reason: String) -> Turn {
        // A session that could not be resumed took nothing: another one will get the messages.
        if self.resume.is_some() && !self.run.heard.load(Ordering::SeqCst) {
            self.inbox.put_back(self.asked.take_humans());
        }
        Turn::End(Attempt::Failed(reason))
    }

    fn flush_context(&mut self) -> Result<(), EngineError> {
        let context = self
            .ctx
            .with_agent(&self.run.id, |e| e.context.flush())
            .flatten();
        self.ctx.journal_context(self.run, context)
    }

    /// Journals that the agent received this human message.
    fn delivered(&self, message: String) -> Result<(), EngineError> {
        self.ctx.append(ExecutionEvent::HumanMessageDelivered {
            step: self.run.step.clone(),
            agent: self.run.id.to_string(),
            message,
        })
    }

    fn error(&self, message: String) -> Result<(), EngineError> {
        *lock(&self.run.trace.error) = Some(message.clone());
        self.ctx.append(ExecutionEvent::AgentError {
            step: self.run.step.clone(),
            agent: self.run.id.to_string(),
            message,
        })
    }

    async fn on_event(&mut self, event: HarnessEvent) -> Result<Option<Turn>, EngineError> {
        self.probe.event(&event);
        let (ctx, run) = (self.ctx, self.run);
        let agent = run.id.to_string();
        if matches!(
            event,
            HarnessEvent::Message { .. }
                | HarnessEvent::Image { .. }
                | HarnessEvent::ToolCall { .. }
                | HarnessEvent::TurnCompleted { .. }
        ) {
            run.heard.store(true, Ordering::SeqCst);
            self.turn_heard = true;
        }
        match event {
            HarnessEvent::SessionStarted { session_id: id } => {
                if self.session_id.as_ref() != Some(&id) {
                    if self.resume.as_ref() != Some(&id) {
                        ctx.append(ExecutionEvent::HarnessSessionId {
                            step: run.step.clone(),
                            agent,
                            session_id: id.clone(),
                        })?;
                    }
                    *lock(&run.trace.session) = Some(id.clone());
                    self.session_id = Some(id);
                }
            }
            HarnessEvent::Plan { steps } => self.planned(steps)?,
            HarnessEvent::ToolResult {
                id,
                output,
                is_error,
            } => {
                let due = self.silence.answered(&id, Instant::now());
                let dir = ctx.folder.run_attachments(&ctx.id);
                let (output, attachments) = journal_result(&dir, output);
                ctx.append(ExecutionEvent::ToolResult {
                    step: run.step.clone(),
                    agent,
                    call_id: id,
                    output,
                    is_error,
                    attachments,
                })?;
                planned::tell_same_file(ctx)?;
                self.after_call(due).await?;
            }
            HarnessEvent::Image { image } => {
                let attachments = store_pictures(&ctx.folder.run_attachments(&ctx.id), &[image]);
                if !attachments.is_empty() {
                    ctx.append(ExecutionEvent::AgentImages {
                        step: run.step.clone(),
                        agent,
                        attachments,
                    })?;
                }
            }
            HarnessEvent::MessageDelta { text } => {
                let last = || ctx.journal.with_state(|state| state.last_seq);
                let typing = &ctx.services.typing;
                if let Some(text) = typing.add(ctx.id.as_str(), &agent, &text, last) {
                    ctx.emit(EngineEvent::Delta {
                        execution: ctx.id.clone(),
                        step: run.step.clone(),
                        agent,
                        text,
                    });
                }
            }
            HarnessEvent::Message { text } => {
                ctx.append(ExecutionEvent::AgentMessage {
                    step: run.step.clone(),
                    agent,
                    text: text.clone(),
                })?;
                self.last_message = Some(text);
            }
            HarnessEvent::ToolCall { id, name, input } => {
                self.silence.called(&name, &id, Instant::now());
                ctx.append(ExecutionEvent::ToolCall {
                    step: run.step.clone(),
                    agent,
                    tool: name.clone(),
                    input: input.clone(),
                    call_id: (!id.is_empty()).then_some(id),
                })?;
                if self.bridged && engine_tool_name(&name).is_some() {
                    return self.bridged_tool(&name, input).await;
                }
            }
            HarnessEvent::PermissionRequested {
                request_id,
                tool,
                input,
            } => return self.permission(&request_id, &tool, input).await,
            HarnessEvent::ContextUse { context } => {
                let context = ctx
                    .with_agent(&run.id, |e| e.context.report(context))
                    .flatten();
                ctx.journal_context(run, context)?;
            }
            HarnessEvent::Compacted {
                tokens_before,
                tokens_after,
            } => {
                ctx.with_agent(&run.id, |e| e.context.compacted(tokens_after));
                ctx.append(ExecutionEvent::ConversationCompacted {
                    step: run.step.clone(),
                    agent,
                    tokens_before,
                    tokens_after,
                })?;
            }
            HarnessEvent::BackgroundCommand(command) => {
                ctx.append(ExecutionEvent::BackgroundCommandChanged(
                    BackgroundCommandChanged {
                        step: run.step.clone(),
                        agent,
                        command,
                    },
                ))?;
            }
            HarnessEvent::OnlyForGood { tool } => {
                ctx.append(ExecutionEvent::AgentError {
                    step: run.step.clone(),
                    agent,
                    message: messages::only_for_good(&tool),
                })?;
            }
            HarnessEvent::SettingsRefused { message } => {
                tracing::debug!(agent = %run.id, message, "the settings need a new process");
                self.reopen = true;
            }
            HarnessEvent::TurnStopped { unread } => return self.stopped(unread, true).await,
            HarnessEvent::TurnCompleted { usage } => return self.completed(agent, usage).await,
            HarnessEvent::SignedOut { message } => {
                if self.inbox.is_stop_asked() {
                    return self.stopped(0, true).await;
                }
                tracing::info!(agent = %run.id, message, "the harness is signed out");
                ctx.withdraw_requests_of(&run.id, SIGNED_OUT)?;
                return Ok(Some(Turn::SignedOut {
                    session: self.session_id.clone().or_else(|| self.resume.clone()),
                    unanswered: self.asked.take_all().unwrap_or_default(),
                    last_message: self.last_message.take(),
                }));
            }
            HarnessEvent::Limits { report } => {
                ctx.services.limits_read(self.account, report);
            }
            HarnessEvent::QuotaExhausted { .. } => {
                if self.inbox.is_stop_asked() {
                    return self.stopped(0, true).await;
                }
                ctx.withdraw_requests_of(&run.id, OUT_OF_CREDIT)?;
                let humans = self.asked.humans();
                let unread = self.unread();
                return Ok(Some(Turn::Exhausted {
                    session: self.session_id.clone().or_else(|| self.resume.clone()),
                    unanswered: self.asked.take_cut(self.turn_heard, unread),
                    humans,
                    last_message: self.last_message.take(),
                }));
            }
            HarnessEvent::Error { message } => {
                if self.stopping.is_none() {
                    self.error(message.clone())?;
                }
                return self.gone(message).await;
            }
            HarnessEvent::Exited { code } => {
                let message = format!("the harness exited during the turn (code {code:?})");
                if self.stopping.is_none() {
                    self.error(message.clone())?;
                }
                return self.gone(message).await;
            }
        }
        Ok(None)
    }

    /// Runs an engine tool asked in the event stream.
    async fn bridged_tool(
        &mut self,
        name: &str,
        input: serde_json::Value,
    ) -> Result<Option<Turn>, EngineError> {
        let outcome = match ToolRequest::from_call(name, input) {
            Ok(request) => tokio::select! {
                biased;
                () = self.inbox.stop_asked() => return self.on_news().await,
                outcome = crate::tools::dispatch(self.ctx, &self.run.id, request) => outcome,
            },
            Err(e) => Err(e),
        };
        if let Err(e) = outcome {
            log_tool_error(self.run, name, &e);
        }
        Ok(None)
    }

    async fn permission(
        &mut self,
        request_id: &str,
        tool: &str,
        input: serde_json::Value,
    ) -> Result<Option<Turn>, EngineError> {
        let decision = if self.stopping.is_some() {
            PermissionDecision::Deny
        } else {
            let agent = self.run.id.to_string();
            let slot = Some(&*self.run.slot);
            tokio::select! {
                biased;
                () = self.inbox.stop_asked() => return self.on_news().await,
                decision = self.ctx.ask_permission(&self.run.step, &agent, tool, input, slot) => decision?,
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
            Err(e) => {
                self.gone(format!("cannot answer the permission: {e}"))
                    .await
            }
        }
    }

    async fn completed(
        &mut self,
        agent: String,
        usage: Option<TokenUsage>,
    ) -> Result<Option<Turn>, EngineError> {
        if self.inbox.end_turn() || self.stopping.is_some() {
            return self.stopped(0, true).await;
        }
        self.probe.end(TurnEnd::Completed);
        let (ctx, run) = (self.ctx, self.run);
        self.drop_reminder();
        self.asked.clear();
        self.flush_context()?;
        if run.team.running().is_empty()
            && !run.team.has_untold()
            && !ctx.has_human_requests(&run.id)
            && !ctx.has_pressing_mail(&run.id)
        {
            ctx.finish_agent_plan(&run.id)?;
        }
        ctx.append(ExecutionEvent::AgentTurnCompleted {
            step: run.step.clone(),
            agent,
            usage: usage.and_then(TokenUsage::counted),
        })?;
        let news = if self.inbox.has_messages() {
            None
        } else {
            match sleep_until_news(ctx, run, &self.inbox, self.parkable()).await {
                Sleep::News(news) => news,
                Sleep::Long => {
                    return Ok(Some(Turn::Asleep {
                        session: self.session_id.clone().unwrap_or_default(),
                        last_message: self.last_message.take(),
                    }));
                }
            }
        };
        match next_turn(ctx, run, &self.inbox, news, &mut self.last_message).await {
            Some(next) => {
                if ctx.is_held() {
                    // Told again after a restart: the journal has it, or says where it stands.
                    run.slot
                        .wait(WaitReason::SubAgents, ctx.wait_resumed())
                        .await;
                }
                self.next(next).await
            }
            None => Ok(Some(Turn::End(Attempt::Completed(
                self.last_message.take(),
            )))),
        }
    }
}

fn log_tool_error(run: &AgentRun, tool: &str, error: &ToolError) {
    tracing::warn!(agent = %run.id, tool, error = %error, "tool call failed");
}
