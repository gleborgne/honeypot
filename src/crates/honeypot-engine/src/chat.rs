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

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use honeypot_config::model::PermissionPolicy;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::{
    Actor, ChatId, EventEnvelope, ExecutionEvent, HarnessKind, MessageDelivery, PermissionDecision,
    ProjectId, RequestId, StepId,
};
use honeypot_harness::{HarnessEvent, HarnessSession, MidTurn, SessionSpec, UserMessage};
use honeypot_mcp::{
    CallerIdentity, Role as McpRole, TOKEN_ENV_VAR, acp_mcp_server, claude_long_wait_env,
    claude_mcp_config,
};
use honeypot_store::EventLog;
use serde::Serialize;
use tokio::sync::{Notify, broadcast, mpsc, oneshot};

use crate::error::EngineError;
use crate::execution::Engine;
use crate::execution::agent::{TokenGuard, effort_name, skill_sources};
use crate::execution::ctx::Services;
use crate::messages::{self, InboxMessage, LiveSession, SentMessage, SessionInfo, journal_output};
use crate::permissions::{self, PolicyVerdict};
use crate::sync::lock;
use crate::{ENV_AGENT, ENV_AGENT_ID, ENV_EXECUTION, ENV_MCP_URL, ENV_ROLE, ENV_STEP};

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
}

/// The chat agent when the root folder defines none: no instructions, default policy.
pub fn default_chat_agent(harness: HarnessKind, model: Option<String>) -> ResolvedAgent {
    ResolvedAgent {
        name: CHAT_AGENT.to_owned(),
        harness,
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
}

impl Default for Chats {
    fn default() -> Self {
        Self {
            live: Mutex::default(),
            starting: tokio::sync::Mutex::new(()),
            events: broadcast::channel(CHANNEL_CAPACITY).0,
        }
    }
}

impl Chats {
    pub fn get(&self, chat: &ChatId) -> Option<Arc<ChatCtx>> {
        lock(&self.live).get(chat).cloned()
    }
}

/// One live chat session.
pub(crate) struct ChatCtx {
    project: ProjectId,
    chat: ChatId,
    policy: PermissionPolicy,
    /// Home folder and repositories: where the policy's `workspace` rules apply.
    workspace: Vec<PathBuf>,
    attachments: PathBuf,
    log: Mutex<EventLog<ExecutionEvent>>,
    events: broadcast::Sender<ChatEvent>,
    live: LiveSession,
    /// A turn is running.
    busy: AtomicBool,
    pending: Mutex<HashMap<RequestId, oneshot::Sender<PermissionDecision>>>,
    stop: Notify,
}

fn step() -> StepId {
    StepId::from(CHAT_STEP)
}

impl ChatCtx {
    fn append(&self, event: ExecutionEvent) -> Result<(), EngineError> {
        let envelope = lock(&self.log).append(event)?;
        let _ = self.events.send(ChatEvent {
            project: self.project.clone(),
            chat: self.chat.clone(),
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
            tracing::error!(chat = %self.chat, error = %e, "cannot journal a chat error");
        }
    }

    fn delivered(&self, ids: Vec<String>) -> Result<(), EngineError> {
        for message in ids {
            self.append(ExecutionEvent::HumanMessageDelivered {
                step: step(),
                agent: CHAT_AGENT.to_owned(),
                message,
            })?;
        }
        Ok(())
    }

    fn send(&self, message: UserMessage) -> Result<SentMessage, EngineError> {
        messages::validate(&message, self.live.accepts_images)?;
        let id = messages::new_message_id();
        let attachments = messages::store_attachments(&self.attachments, &id, &message.images)?;
        let delivery = if self.busy.load(Ordering::SeqCst) {
            self.live.delivery()
        } else {
            MessageDelivery::Immediate
        };
        self.append(ExecutionEvent::HumanMessage {
            step: step(),
            agent: CHAT_AGENT.to_owned(),
            id: id.clone(),
            text: message.text.clone(),
            attachments: attachments.clone(),
            delivery,
            by: Actor::Human,
        })?;
        let sent = InboxMessage {
            id: id.clone(),
            message,
        };
        if self.live.inbox.send(sent).is_err() {
            self.error(format!(
                "message {id} was not delivered: the chat session ended"
            ));
            return Err(EngineError::AgentNotRunning(CHAT_AGENT.to_owned()));
        }
        Ok(SentMessage {
            id,
            delivery,
            attachments,
        })
    }

    /// Decides a permission request: by the chat agent's policy, otherwise asks the human.
    async fn ask_permission(
        &self,
        tool: &str,
        input: serde_json::Value,
    ) -> Result<PermissionDecision, EngineError> {
        let dirs = permissions::Dirs {
            workspace: &self.workspace,
            artifacts: &[],
        };
        match permissions::evaluate(&self.policy, tool, &input, &dirs) {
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
    ) -> Result<(), EngineError> {
        let tx = lock(&self.pending)
            .remove(request)
            .ok_or_else(|| EngineError::UnknownRequest(request.clone()))?;
        self.append(ExecutionEvent::PermissionAnswered {
            request: request.clone(),
            decision,
        })?;
        let _ = tx.send(decision);
        Ok(())
    }
}

impl Engine {
    /// Sends a message from the human to a free chat, starting its session when it is
    /// not running (first message, or after a restart: the harness session is resumed).
    pub async fn send_chat_message(
        &self,
        spec: ChatSpec,
        message: UserMessage,
    ) -> Result<SentMessage, EngineError> {
        let ctx = match self.services.chats.get(&spec.chat) {
            Some(ctx) => ctx,
            None => {
                let _starting = self.services.chats.starting.lock().await;
                match self.services.chats.get(&spec.chat) {
                    Some(ctx) => ctx,
                    None => start_chat(&self.services, spec).await?,
                }
            }
        };
        ctx.send(message)
    }

    /// Answers a permission request of a chat.
    pub fn answer_chat_permission(
        &self,
        chat: &ChatId,
        request: &RequestId,
        decision: PermissionDecision,
    ) -> Result<(), EngineError> {
        self.services
            .chats
            .get(chat)
            .ok_or_else(|| EngineError::UnknownChat(chat.clone()))?
            .answer_permission(request, decision)
    }

    /// Durable events of every chat.
    pub fn subscribe_chats(&self) -> broadcast::Receiver<ChatEvent> {
        self.services.chats.events.subscribe()
    }

    /// The running session of a chat, if any.
    pub fn chat_session(&self, chat: &ChatId) -> Option<SessionInfo> {
        self.services
            .chats
            .get(chat)
            .map(|c| c.live.info(c.busy.load(Ordering::SeqCst)))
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
}

/// The harness session id the chat journal last recorded.
fn last_session_id(events: &[EventEnvelope<ExecutionEvent>]) -> Option<String> {
    events.iter().rev().find_map(|e| match &e.event {
        ExecutionEvent::HarnessSessionId { session_id, .. } => Some(session_id.clone()),
        _ => None,
    })
}

async fn start_chat(services: &Arc<Services>, spec: ChatSpec) -> Result<Arc<ChatCtx>, EngineError> {
    let layout = &services.layout;
    let agent = spec.agent;
    let kind = agent.harness;
    let harness = services
        .harnesses
        .get(kind)
        .ok_or_else(|| EngineError::Invalid(format!("no harness registered for {kind}")))?;
    let bridged = services.harnesses.bridges_tools(kind);
    let (log, existing) = EventLog::open(layout.chat_events(&spec.project, &spec.chat))?;
    let resume = last_session_id(&existing);

    let mut env = BTreeMap::from([
        (ENV_EXECUTION.to_owned(), spec.chat.to_string()),
        (ENV_AGENT_ID.to_owned(), CHAT_AGENT.to_owned()),
        (ENV_AGENT.to_owned(), agent.name.clone()),
        (ENV_STEP.to_owned(), CHAT_STEP.to_owned()),
        (ENV_ROLE.to_owned(), "chat".to_owned()),
    ]);
    let mut mcp_config = None;
    let mut token = None;
    if let Some(link) = services.mcp.as_ref().filter(|_| !bridged) {
        let t = link.registry.register(CallerIdentity {
            project: spec.project.to_string(),
            execution: spec.chat.to_string(),
            task: None,
            step: None,
            agent: CHAT_AGENT.to_owned(),
            role: McpRole::Chat,
        });
        env.insert(TOKEN_ENV_VAR.to_owned(), t.expose().to_owned());
        env.insert(ENV_MCP_URL.to_owned(), link.url.clone());
        mcp_config = Some(match kind {
            HarnessKind::Codex | HarnessKind::Antigravity => {
                serde_json::json!({ "mcpServers": [acp_mcp_server(&link.url, &t)] })
            }
            _ => claude_mcp_config(&link.url, &t),
        });
        if kind == HarnessKind::Claude {
            for (key, value) in claude_long_wait_env() {
                env.insert(key.to_owned(), value);
            }
        }
        token = Some(TokenGuard {
            registry: link.registry.clone(),
            token: t,
        });
    }
    crate::git_env::add_platform_git_config(&mut env);

    let session_spec = SessionSpec {
        workdir: spec.home.clone(),
        additional_dirs: spec.repos.clone(),
        model: agent.model.clone(),
        effort: effort_name(&agent),
        system_prompt: agent.instructions.clone(),
        mcp_config,
        resume,
        env,
        user_settings: agent.user_settings,
        session_dir: Some(
            layout
                .sessions_dir()
                .join(format!("chat-{}", spec.chat.as_str())),
        ),
        skills: skill_sources(&agent),
        mcp_servers: agent.mcp_servers.clone(),
        tools: agent.tools.clone(),
    };
    let session = harness
        .start(session_spec)
        .await
        .map_err(|e| EngineError::Invalid(format!("cannot start the chat session: {e}")))?;

    let (tx, inbox) = mpsc::unbounded_channel();
    let mut workspace = vec![spec.home];
    workspace.extend(spec.repos);
    let ctx = Arc::new(ChatCtx {
        project: spec.project.clone(),
        chat: spec.chat.clone(),
        policy: agent.permissions.clone(),
        workspace,
        attachments: layout.chat_attachments(&spec.project, &spec.chat),
        log: Mutex::new(log),
        events: services.chats.events.clone(),
        live: LiveSession {
            inbox: tx,
            mid_turn: session.mid_turn(),
            accepts_images: session.accepts_images(),
        },
        busy: AtomicBool::new(false),
        pending: Mutex::default(),
        stop: Notify::new(),
    });
    ctx.append(ExecutionEvent::AgentSessionStarted {
        step: step(),
        agent: CHAT_AGENT.to_owned(),
        name: agent.name.clone(),
        harness: kind,
        model: agent.model.clone(),
    })?;
    lock(&services.chats.live).insert(spec.chat, Arc::clone(&ctx));
    tokio::spawn(run_chat(
        Arc::downgrade(services),
        Arc::clone(&ctx),
        session,
        inbox,
        token,
    ));
    Ok(ctx)
}

/// The chat loop: delivers the human's messages and journals the harness events.
async fn run_chat(
    services: Weak<Services>,
    ctx: Arc<ChatCtx>,
    mut session: Box<dyn HarnessSession>,
    mut inbox: mpsc::UnboundedReceiver<InboxMessage>,
    _token: Option<TokenGuard>,
) {
    if let Err(e) = chat_loop(&ctx, session.as_mut(), &mut inbox).await {
        tracing::error!(chat = %ctx.chat, error = %e, "chat session failed");
    }
    if let Some(services) = services.upgrade() {
        let mut live = lock(&services.chats.live);
        if live.get(&ctx.chat).is_some_and(|c| Arc::ptr_eq(c, &ctx)) {
            live.remove(&ctx.chat);
        }
    }
    ctx.busy.store(false, Ordering::SeqCst);
    lock(&ctx.pending).clear();
    inbox.close();
    while let Ok(late) = inbox.try_recv() {
        ctx.error(format!(
            "message {} was not delivered: the chat session ended",
            late.id
        ));
    }
    if let Err(e) = session.stop().await {
        tracing::debug!(chat = %ctx.chat, error = %e, "stopping the chat session");
    }
}

async fn chat_loop(
    ctx: &ChatCtx,
    session: &mut dyn HarnessSession,
    inbox: &mut mpsc::UnboundedReceiver<InboxMessage>,
) -> Result<(), EngineError> {
    let agent = CHAT_AGENT.to_owned();
    let mut busy = false;
    let mut session_id: Option<String> = None;
    // Messages written during a turn, for a harness without mid-turn input.
    let mut held: Vec<InboxMessage> = Vec::new();
    loop {
        tokio::select! {
            biased;
            () = ctx.stop.notified() => return Ok(()),
            message = inbox.recv() => {
                let Some(message) = message else { return Ok(()) };
                if !busy {
                    let id = message.id.clone();
                    if let Err(e) = session.send(message.message).await {
                        ctx.error(format!("cannot deliver message {id}: {e}"));
                        return Ok(());
                    }
                    ctx.delivered(vec![id])?;
                    busy = true;
                    ctx.busy.store(true, Ordering::SeqCst);
                } else {
                    match session.mid_turn() {
                        MidTurn::Queue => held.push(message),
                        MidTurn::Deliver => {
                            if let Err(e) = session.send(message.message).await {
                                ctx.error(format!("cannot deliver message {}: {e}", message.id));
                            }
                        }
                    }
                }
            }
            event = session.next_event(), if busy => {
                let Some(event) = event else {
                    ctx.error("the chat session ended during the turn".to_owned());
                    return Ok(());
                };
                match event {
                    HarnessEvent::SessionStarted { session_id: id } => {
                        if session_id.as_ref() != Some(&id) {
                            ctx.append(ExecutionEvent::HarnessSessionId {
                                step: step(),
                                agent: agent.clone(),
                                session_id: id.clone(),
                            })?;
                            session_id = Some(id);
                        }
                    }
                    HarnessEvent::MessageDelta { .. } => {}
                    HarnessEvent::Plan { .. } => {}
                    HarnessEvent::Message { text } => ctx.append(ExecutionEvent::AgentMessage {
                        step: step(),
                        agent: agent.clone(),
                        text,
                    })?,
                    HarnessEvent::ToolCall { id, name, input } => {
                        ctx.append(ExecutionEvent::ToolCall {
                            step: step(),
                            agent: agent.clone(),
                            tool: name,
                            input,
                            call_id: (!id.is_empty()).then_some(id),
                        })?;
                    }
                    HarnessEvent::ToolResult { id, output, is_error } => {
                        ctx.append(ExecutionEvent::ToolResult {
                            step: step(),
                            agent: agent.clone(),
                            call_id: id,
                            output: journal_output(output),
                            is_error,
                        })?;
                    }
                    HarnessEvent::PermissionRequested { request_id, tool, input } => {
                        let decision = match ctx.ask_permission(&tool, input).await? {
                            PermissionDecision::AllowOnce
                            | PermissionDecision::AllowAlwaysProject
                            | PermissionDecision::AllowAlwaysAgent => {
                                honeypot_harness::PermissionDecision::Allow
                            }
                            PermissionDecision::Deny => honeypot_harness::PermissionDecision::Deny,
                        };
                        if let Err(e) = session.answer_permission(&request_id, decision).await {
                            ctx.error(format!("cannot answer the permission: {e}"));
                            return Ok(());
                        }
                    }
                    HarnessEvent::TurnCompleted { .. } => {
                        ctx.append(ExecutionEvent::AgentTurnCompleted {
                            step: step(),
                            agent: agent.clone(),
                        })?;
                        while let Ok(message) = inbox.try_recv() {
                            held.push(message);
                        }
                        if held.is_empty() {
                            busy = false;
                            ctx.busy.store(false, Ordering::SeqCst);
                            continue;
                        }
                        let ids: Vec<String> = held.iter().map(|m| m.id.clone()).collect();
                        let merged = UserMessage::merge(held.drain(..).map(|m| m.message));
                        if let Err(e) = session.send(merged).await {
                            ctx.error(format!("cannot send the human message: {e}"));
                            return Ok(());
                        }
                        ctx.delivered(ids)?;
                    }
                    HarnessEvent::QuotaExhausted { .. } => {
                        ctx.error("the quota of the chat harness is exhausted".to_owned());
                        return Ok(());
                    }
                    HarnessEvent::Error { message } => {
                        ctx.error(message);
                        return Ok(());
                    }
                    HarnessEvent::Exited { code } => {
                        ctx.error(format!("the harness exited during the turn (code {code:?})"));
                        return Ok(());
                    }
                }
            }
        }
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
