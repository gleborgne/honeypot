//! Free chats (§9): a conversation with one agent, in a project, outside any orchestration.
//!
//! - The session starts on the first message, in the project's home folder, with the
//!   project's repositories as additional directories (current branch, no worktree).
//! - It stays alive between turns; a message sent while idle starts a turn, one sent
//!   during a turn is delivered at once or held for the turn end, like for the agents of
//!   an execution (see `execution::agent::turn::play_turn`).
//! - Its journal is `chats/<id>/events.jsonl` in the data folder, with the same events as
//!   the agents of an execution (step and agent `chat`), so the transcript projection
//!   reads both. Every durable event is broadcast as a [`ChatEvent`].
//! - Permissions follow the policy of the chat agent; what it does not cover waits for the
//!   human ([`Engine::answer_chat_permission`]). Claude asks over the internal MCP server
//!   with the `chat` role; bridged harnesses ask in their event stream.
//! - After a restart, the next message resumes the harness session (its id is journaled
//!   as `HarnessSessionId`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use honeypot_config::model::PermissionPolicy;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::answered::DeviceRef;
use honeypot_core::projection::AccountInUse;
use honeypot_core::sent::sent_in_run;
use honeypot_core::{
    Actor, ChatId, ContextUse, EventEnvelope, ExecutionEvent, HarnessKind, MessageDelivery,
    PermissionDecision, ProjectId, RequestId, SessionControls, SessionSettings, StepId,
};
use honeypot_harness::{LiveSettings, MidTurn, UserMessage};
use honeypot_store::EventLog;
use serde::Serialize;
use tokio::sync::{Notify, broadcast, oneshot, watch};

use crate::accounts::AccountHost;
use crate::error::EngineError;
use crate::execution::Engine;
use crate::execution::ctx::Services;
use crate::mailbox::{InboxMessage, Mailbox};
use crate::messages::{self, LiveSession, Sending, SentMessage, SessionInfo};
use crate::permissions::{self, PolicyVerdict};
use crate::sync::lock;
use crate::turns::{ContextMeter, wanted};
use crate::typing::{Typed, Typing};

mod accounts;
mod control;
mod session;
mod turn;

/// Step and agent id of every chat event (the transcript key).
pub const CHAT_STEP: &str = "chat";
/// Default agent definition of the chats.
pub const CHAT_AGENT: &str = "chat";

const CHANNEL_CAPACITY: usize = 1024;

/// What a chat runs: given by the caller on each message, used when the session starts.
#[derive(Debug, Clone)]
pub struct ChatSpec {
    pub project: ProjectId,
    pub chat: ChatId,
    /// The project's home folder: the session's working directory.
    pub home: PathBuf,
    /// The project's repositories (additional directories).
    pub repos: Vec<PathBuf>,
    /// The chat agent, with the harness and model fixed at the chat creation.
    pub agent: ResolvedAgent,
    /// It reads the project and never changes it.
    pub read_only: bool,
}

/// The chat agent when the root folder defines none: no instructions, default policy.
pub fn default_chat_agent(harness: HarnessKind, model: Option<String>) -> ResolvedAgent {
    ResolvedAgent {
        name: CHAT_AGENT.to_owned(),
        harness,
        command: None,
        model,
        effort: None,
        instructions: None,
        skills: Vec::new(),
        skill_dirs: BTreeMap::new(),
        tools: Default::default(),
        permissions: PermissionPolicy::default(),
        mcp_servers: Vec::new(),
        user_settings: true,
        fallback: None,
    }
}

/// A durable event of a chat journal.
#[derive(Debug, Clone, Serialize)]
pub struct ChatEvent {
    pub project: ProjectId,
    pub chat: ChatId,
    pub envelope: EventEnvelope<ExecutionEvent>,
}

/// The live chats.
pub(crate) struct Chats {
    live: Mutex<HashMap<ChatId, Arc<ChatCtx>>>,
    /// Serializes the session starts (two first messages at once).
    starting: tokio::sync::Mutex<()>,
    pub events: broadcast::Sender<ChatEvent>,
    /// The chats whose agent finished a paragraph of the message it is writing.
    pub typed: broadcast::Sender<(ProjectId, ChatId)>,
}

impl Default for Chats {
    fn default() -> Self {
        Self {
            live: Mutex::default(),
            starting: tokio::sync::Mutex::new(()),
            events: broadcast::channel(CHANNEL_CAPACITY).0,
            typed: broadcast::channel(CHANNEL_CAPACITY).0,
        }
    }
}

impl Chats {
    pub fn get(&self, chat: &ChatId) -> Option<Arc<ChatCtx>> {
        lock(&self.live).get(chat).cloned()
    }

    /// Those whose agent answers now, and does not wait for a permission.
    pub fn at_work(&self) -> Vec<ChatId> {
        lock(&self.live)
            .iter()
            .filter(|(_, ctx)| ctx.inbox.turn_runs() && lock(&ctx.pending).is_empty())
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The chat if it runs. One that is ending is waited for: its journal is free after that.
    async fn open(&self, chat: &ChatId) -> Option<Arc<ChatCtx>> {
        let ctx = self.get(chat)?;
        if !ctx.inbox.is_closed() {
            return Some(ctx);
        }
        ctx.until_ended().await;
        None
    }
}

/// What of a live chat changes while it runs.
struct State {
    settings: SessionSettings,
    context: ContextMeter,
    live: LiveSession,
    /// It waits for the human to sign in to its harness.
    signed_out: bool,
    /// The account chosen for it. `None`: it never started.
    pinned: Option<AccountInUse>,
    /// Nothing is left of that account: it waits for credit, or for another one.
    out_of_credit: bool,
}

/// One live chat.
pub(crate) struct ChatCtx {
    spec: ChatSpec,
    /// Home folder and repositories: where the policy's `workspace` rules apply.
    workspace: Vec<PathBuf>,
    attachments: PathBuf,
    log: Mutex<EventLog<ExecutionEvent>>,
    /// The ids of what the human wrote in it.
    sent: Mutex<HashSet<String>>,
    events: broadcast::Sender<ChatEvent>,
    typing: Arc<Typing>,
    typed: broadcast::Sender<(ProjectId, ChatId)>,
    inbox: Mailbox,
    controls: SessionControls,
    /// Model and effort of the chat, before what the human chose since.
    defaults: LiveSettings,
    state: Mutex<State>,
    pending: Mutex<HashMap<RequestId, oneshot::Sender<PermissionDecision>>>,
    stop: Notify,
    /// What keeps the accounts of the harnesses.
    accounts: Option<Arc<dyn AccountHost>>,
    /// Its process is gone and its journal closed: it can start again.
    ended: watch::Sender<bool>,
}

fn step() -> StepId {
    StepId::from(CHAT_STEP)
}

impl ChatCtx {
    fn append(&self, event: ExecutionEvent) -> Result<(), EngineError> {
        // Told before the next one is written, so that nobody hears them in another order.
        let mut log = lock(&self.log);
        let envelope = log.append(event)?;
        if let Some(id) = sent_in_run(&envelope.event) {
            lock(&self.sent).insert(id.to_owned());
        }
        let _ = self.events.send(ChatEvent {
            project: self.spec.project.clone(),
            chat: self.spec.chat.clone(),
            envelope,
        });
        Ok(())
    }

    fn error(&self, message: String) {
        if let Err(e) = self.append(ExecutionEvent::AgentError {
            step: step(),
            agent: CHAT_AGENT.to_owned(),
            message,
        }) {
            tracing::error!(chat = %self.spec.chat, error = %e, "cannot journal a chat error");
        }
    }

    fn delivered(&self, message: String) -> Result<(), EngineError> {
        self.append(ExecutionEvent::HumanMessageDelivered {
            step: step(),
            agent: CHAT_AGENT.to_owned(),
            message,
        })
    }

    fn journal_context(&self, context: Option<ContextUse>) -> Result<(), EngineError> {
        match context {
            Some(context) => self.append(ExecutionEvent::AgentContext {
                step: step(),
                agent: CHAT_AGENT.to_owned(),
                context,
            }),
            None => Ok(()),
        }
    }

    /// The turn that asked is over: nobody waits for the answers.
    fn withdraw_requests(&self) {
        let requests: Vec<RequestId> = lock(&self.pending).drain().map(|(id, _)| id).collect();
        if requests.is_empty() {
            return;
        }
        if let Err(e) = self.append(ExecutionEvent::RequestsWithdrawn {
            requests,
            reason: None,
        }) {
            tracing::error!(chat = %self.spec.chat, error = %e, "cannot journal a withdrawal");
        }
    }

    fn info(&self) -> SessionInfo {
        let state = lock(&self.state);
        let runs = wanted(&state.settings, &self.defaults);
        SessionInfo {
            busy: self.inbox.turn_runs(),
            accepts_images: state.live.accepts_images,
            queues_mid_turn: state.live.mid_turn == MidTurn::Queue,
            controls: self.controls,
            settings: state.settings.clone(),
            model: runs.model,
            effort: runs.effort,
            context: state.context.now(),
            signed_out: state.signed_out,
            account: state.pinned.as_ref().and_then(|p| p.account.clone()),
            out_of_credit: state.out_of_credit,
        }
    }

    fn send(&self, message: UserMessage, sending: Sending) -> Result<SentMessage, EngineError> {
        let (live, signed_out) = {
            let state = lock(&self.state);
            (state.live, state.signed_out)
        };
        messages::validate(&message, live.accepts_images)?;
        let again = (sending.id.as_ref()).is_some_and(|id| lock(&self.sent).contains(id));
        let hold = sending.hold;
        let id = sending.id.unwrap_or_else(messages::new_message_id);
        let attachments = messages::store_attachments(&self.attachments, &id, &message.images)?;
        let (delivery, hold) = if self.inbox.turn_runs() || signed_out {
            live.delivery(&self.inbox, hold)
        } else {
            (MessageDelivery::Immediate, false)
        };
        let event = ExecutionEvent::HumanMessage {
            step: step(),
            agent: CHAT_AGENT.to_owned(),
            id: id.clone(),
            text: message.text.clone(),
            attachments: attachments.clone(),
            delivery,
            by: Actor::Human,
        };
        let sent = InboxMessage {
            id: id.clone(),
            message,
            attachments: attachments.clone(),
            by: Actor::Human,
            delivery,
            hold,
            tracked: false,
        };
        match again {
            true => self.inbox.push_again(sent)?,
            false => self.inbox.push(sent, || self.append(event))?,
        }
        Ok(SentMessage {
            id,
            delivery,
            attachments,
        })
    }

    /// Decides a permission request: by the chat agent's policy and the access mode of the
    /// chat, otherwise asks the human.
    async fn ask_permission(
        &self,
        tool: &str,
        input: serde_json::Value,
    ) -> Result<PermissionDecision, EngineError> {
        let dirs = permissions::Dirs {
            workspace: &self.workspace,
            artifacts: &[],
        };
        let mode = lock(&self.state).settings.mode;
        let rules = permissions::evaluate(&self.spec.agent.permissions, tool, &input, &dirs);
        match permissions::access::decide(mode, rules, || false, tool, &input, &dirs) {
            PolicyVerdict::Allow => return Ok(PermissionDecision::AllowOnce),
            PolicyVerdict::Deny => return Ok(PermissionDecision::Deny),
            PolicyVerdict::Ask => {}
        }
        let request = RequestId::new();
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(request.clone(), tx);
        if let Err(e) = self.append(ExecutionEvent::PermissionRequested {
            request: request.clone(),
            step: step(),
            agent: CHAT_AGENT.to_owned(),
            tool: tool.to_owned(),
            input,
        }) {
            lock(&self.pending).remove(&request);
            return Err(e);
        }
        // A chat stopped while waiting denies the request.
        Ok(rx.await.unwrap_or(PermissionDecision::Deny))
    }

    fn answer_permission(
        &self,
        request: &RequestId,
        decision: PermissionDecision,
        device: Option<DeviceRef>,
    ) -> Result<(), EngineError> {
        let mut pending = lock(&self.pending);
        if !pending.contains_key(request) {
            return Err(EngineError::UnknownRequest(request.clone()));
        }
        // Journal first: when it cannot be written, the request still waits.
        self.append(ExecutionEvent::PermissionAnswered {
            request: request.clone(),
            decision,
            device,
        })?;
        if let Some(tx) = pending.remove(request) {
            let _ = tx.send(decision);
        }
        Ok(())
    }
}

impl Engine {
    /// The running chat, started when it is not (first message, or after a restart: the
    /// harness session is resumed).
    async fn open_chat(&self, spec: ChatSpec) -> Result<Arc<ChatCtx>, EngineError> {
        let chats = &self.services.chats;
        if let Some(ctx) = chats.get(&spec.chat).filter(|c| !c.inbox.is_closed()) {
            return Ok(ctx);
        }
        let _starting = chats.starting.lock().await;
        match chats.open(&spec.chat).await {
            Some(ctx) => Ok(ctx),
            None => session::start_chat(&self.services, spec).await,
        }
    }

    /// Sends a message from the human to a free chat, starting its session when it is
    /// not running.
    pub async fn send_chat_message(
        &self,
        spec: ChatSpec,
        message: UserMessage,
        sending: impl Into<Sending>,
    ) -> Result<SentMessage, EngineError> {
        let sending = sending.into();
        let ctx = self.open_chat(spec.clone()).await?;
        match ctx.send(message.clone(), sending.clone()) {
            // It ended just now: once more, with a new session.
            Err(EngineError::AgentNotRunning(_)) => {
                self.open_chat(spec).await?.send(message, sending)
            }
            sent => sent,
        }
    }

    /// Whether the human already wrote the message `id` in a running chat. `None`: it does not
    /// run, only its journal knows.
    pub fn chat_has(&self, chat: &ChatId, id: &str) -> Option<bool> {
        let ctx = self.services.chats.get(chat)?;
        Some(lock(&ctx.sent).contains(id))
    }

    /// Answers a permission request of a chat.
    pub fn answer_chat_permission(
        &self,
        chat: &ChatId,
        request: &RequestId,
        decision: PermissionDecision,
    ) -> Result<(), EngineError> {
        self.answer_chat_permission_from(chat, request, decision, None)
    }

    /// The same, from a paired phone when `device` is set.
    pub fn answer_chat_permission_from(
        &self,
        chat: &ChatId,
        request: &RequestId,
        decision: PermissionDecision,
        device: Option<DeviceRef>,
    ) -> Result<(), EngineError> {
        self.services
            .chats
            .get(chat)
            .ok_or_else(|| EngineError::UnknownChat(chat.clone()))?
            .answer_permission(request, decision, device)
    }

    /// Durable events of every chat.
    pub fn subscribe_chats(&self) -> broadcast::Receiver<ChatEvent> {
        self.services.chats.events.subscribe()
    }

    /// The chats whose agent just finished a paragraph: [`Engine::chat_typed`] gives it.
    pub fn subscribe_chats_typed(&self) -> broadcast::Receiver<(ProjectId, ChatId)> {
        self.services.chats.typed.subscribe()
    }

    /// The finished paragraphs of the message the agent of a chat is writing.
    pub fn chat_typed(&self, chat: &ChatId) -> Option<Typed> {
        self.services.typing.read(chat.as_str(), CHAT_AGENT)
    }

    /// The same for an agent of a run.
    pub fn typed(&self, execution: &honeypot_core::ExecutionId, agent: &str) -> Option<Typed> {
        self.services.typing.read(execution.as_str(), agent)
    }

    /// The running session of a chat, if any.
    pub fn chat_session(&self, chat: &ChatId) -> Option<SessionInfo> {
        self.services
            .chats
            .get(chat)
            .filter(|c| !c.inbox.is_closed())
            .map(|c| c.info())
    }

    /// The permissions the agent of a chat waits for now; none when it does not run.
    pub fn chat_waiting(&self, chat: &ChatId) -> Vec<RequestId> {
        let running = (self.services.chats.get(chat)).filter(|c| !c.inbox.is_closed());
        let Some(ctx) = running else {
            return Vec::new();
        };
        let pending = lock(&ctx.pending);
        let mut waiting: Vec<RequestId> = (pending.iter())
            .filter(|(_, tx)| !tx.is_closed())
            .map(|(request, _)| request.clone())
            .collect();
        waiting.sort();
        waiting
    }

    /// Stops the session of a chat (it resumes on the next message).
    pub fn stop_chat(&self, chat: &ChatId) -> bool {
        match self.services.chats.get(chat) {
            Some(ctx) => {
                ctx.stop.notify_one();
                true
            }
            None => false,
        }
    }

    /// Stops a chat for good and waits, `limit` at most, until its process is gone and its
    /// journal closed. `false`: it still runs.
    pub async fn end_chat(&self, chat: &ChatId, limit: std::time::Duration) -> bool {
        let chats = &self.services.chats;
        let ended = async {
            // One that starts now is stopped too.
            let _starting = chats.starting.lock().await;
            if let Some(ctx) = chats.get(chat) {
                ctx.stop.notify_one();
                ctx.until_ended().await;
            }
        };
        tokio::time::timeout(limit, ended).await.is_ok()
    }

    /// Stops every chat and waits, `limit` at most, until their processes are gone.
    pub async fn stop_chats(&self, limit: std::time::Duration) {
        let chats: Vec<Arc<ChatCtx>> = lock(&self.services.chats.live).values().cloned().collect();
        for ctx in &chats {
            ctx.stop.notify_one();
        }
        let ended = async {
            for ctx in &chats {
                ctx.until_ended().await;
            }
        };
        let _ = tokio::time::timeout(limit, ended).await;
    }
}

impl ChatCtx {
    async fn until_ended(&self) {
        // The sender lives in `self`.
        let _ = self.ended.subscribe().wait_for(|ended| *ended).await;
    }
}

/// Permission request of a chat agent over MCP (Claude's permission prompt tool).
pub(crate) async fn mcp_permission(
    services: &Services,
    chat: &str,
    tool: &str,
    input: serde_json::Value,
) -> Result<PermissionDecision, EngineError> {
    let chat = ChatId::from(chat.to_owned());
    let ctx = services
        .chats
        .get(&chat)
        .ok_or(EngineError::UnknownChat(chat))?;
    ctx.ask_permission(tool, input).await
}
