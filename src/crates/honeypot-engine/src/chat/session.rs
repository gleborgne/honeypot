//! The sessions of a live chat: the first one, those that resume it, its end.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

use honeypot_core::{ContextUse, EventEnvelope, ExecutionEvent, HarnessKind, projection};
use honeypot_harness::{HarnessSession, LiveSettings, SessionSpec, UserMessage};
use honeypot_mcp::{
    CallerIdentity, Role as McpRole, TOKEN_ENV_VAR, acp_mcp_server, claude_long_wait_env,
    claude_mcp_config,
};
use honeypot_store::EventLog;
use tokio::sync::{Notify, watch};

use crate::error::EngineError;
use crate::execution::agent::{TokenGuard, effort_name, skill_sources};
use crate::execution::ctx::Services;
use crate::mailbox::{InboxMessage, Mailbox};
use crate::messages::{LiveSession, load_images};
use crate::sync::lock;
use crate::turns::{ContextMeter, Outgoing, wanted};
use crate::unread::Sent;
use crate::{ENV_AGENT, ENV_AGENT_ID, ENV_EXECUTION, ENV_MCP_URL, ENV_ROLE, ENV_STEP};

use super::turn::{End, play};
use super::{CHAT_AGENT, CHAT_STEP, ChatCtx, ChatSpec, State, step};

/// A started session, with the settings it runs with.
struct Started {
    session: Box<dyn HarnessSession>,
    applied: LiveSettings,
    _token: Option<TokenGuard>,
}

/// The harness session id the chat journal last recorded.
fn last_session_id(events: &[EventEnvelope<ExecutionEvent>]) -> Option<String> {
    events.iter().rev().find_map(|e| match &e.event {
        ExecutionEvent::HarnessSessionId { session_id, .. } => Some(session_id.clone()),
        _ => None,
    })
}

/// The model of the last session.
fn last_model(events: &[EventEnvelope<ExecutionEvent>]) -> Option<&Option<String>> {
    events.iter().rev().find_map(|e| match &e.event {
        ExecutionEvent::AgentSessionStarted { model, .. } => Some(model),
        _ => None,
    })
}

/// Starts the chat where its journal left it: what waited still waits, and what a signed-out
/// harness left without an answer is said again.
pub(super) async fn start_chat(
    services: &Arc<Services>,
    spec: ChatSpec,
) -> Result<Arc<ChatCtx>, EngineError> {
    let layout = &services.layout;
    let kind = spec.agent.harness;
    let harness = services
        .harnesses
        .get(kind)
        .ok_or_else(|| EngineError::Invalid(format!("no harness registered for {kind}")))?;
    let (log, existing) = EventLog::open(layout.chat_events(&spec.project, &spec.chat))?;
    let attachments = layout.chat_attachments(&spec.project, &spec.chat);
    let resume = last_session_id(&existing);
    let opening = projection::unanswered(&existing, CHAT_AGENT).map(|(text, files)| Outgoing {
        text: Some(UserMessage {
            text,
            images: load_images(&attachments, &files),
        }),
        attachments: files,
        humans: Vec::new(),
    });
    let settings = projection::agent_settings(&existing, CHAT_AGENT);
    let defaults = LiveSettings {
        model: spec.agent.model.clone(),
        effort: effort_name(&spec.agent),
    };
    // Another model has another window, and counts otherwise.
    let context = match last_model(&existing) {
        Some(last) if *last == wanted(&settings, &defaults).model => {
            projection::agent_context(&existing, CHAT_AGENT)
        }
        _ => ContextUse::default(),
    };
    let inbox = Mailbox::new(CHAT_AGENT);
    // They go after the next message, or when the human sends them.
    let waiting = Sent::of(&existing, CHAT_AGENT).unread(&attachments);
    inbox.put_back(
        waiting
            .into_iter()
            .map(|m| InboxMessage { hold: true, ..m })
            .collect(),
    );
    let mut workspace = vec![spec.home.clone()];
    workspace.extend(spec.repos.iter().cloned());
    let ctx = Arc::new(ChatCtx {
        workspace,
        attachments,
        log: Mutex::new(log),
        events: services.chats.events.clone(),
        inbox,
        controls: harness.controls(),
        defaults,
        state: Mutex::new(State {
            settings,
            context: ContextMeter::new(context),
            live: LiveSession {
                mid_turn: honeypot_harness::MidTurn::Queue,
                accepts_images: true,
            },
            signed_out: false,
        }),
        pending: Mutex::default(),
        stop: Notify::new(),
        accounts: services.account_host(),
        ended: watch::Sender::new(false),
        spec,
    });
    let sign_ins = services.sign_in.count(kind);
    let first = start_session(services, &ctx, resume.clone()).await?;
    lock(&services.chats.live).insert(ctx.spec.chat.clone(), Arc::clone(&ctx));
    tokio::spawn(run_chat(
        Arc::downgrade(services),
        Arc::clone(&ctx),
        first,
        sign_ins,
        resume,
        opening,
    ));
    Ok(ctx)
}

async fn start_session(
    services: &Services,
    ctx: &ChatCtx,
    resume: Option<String>,
) -> Result<Started, EngineError> {
    let spec = &ctx.spec;
    let agent = &spec.agent;
    let kind = agent.harness;
    let harness = services
        .harnesses
        .get(kind)
        .ok_or_else(|| EngineError::Invalid(format!("no harness registered for {kind}")))?;
    let bridged = services.harnesses.bridges_tools(kind);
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
            hidden: services.harnesses.hidden_outside_runs(agent),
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

    let applied = wanted(&lock(&ctx.state).settings, &ctx.defaults);
    let session_spec = SessionSpec {
        workdir: spec.home.clone(),
        additional_dirs: spec.repos.clone(),
        command: agent.command.clone(),
        model: applied.model.clone(),
        effort: applied.effort.clone(),
        system_prompt: agent.instructions.clone(),
        mcp_config,
        resume,
        env,
        user_settings: agent.user_settings,
        session_dir: Some(
            services
                .layout
                .sessions_dir()
                .join(format!("chat-{}", spec.chat.as_str())),
        ),
        skills: skill_sources(agent),
        mcp_servers: agent.mcp_servers.clone(),
        tools: agent.tools.clone(),
    };
    let session = harness
        .start(session_spec)
        .await
        .map_err(|e| EngineError::Invalid(format!("cannot start the chat session: {e}")))?;
    {
        let mut state = lock(&ctx.state);
        state.live = LiveSession {
            mid_turn: session.mid_turn(),
            accepts_images: session.accepts_images(),
        };
        state.context.start(kind, applied.model.clone());
    }
    ctx.append(ExecutionEvent::AgentSessionStarted {
        step: step(),
        agent: CHAT_AGENT.to_owned(),
        name: agent.name.clone(),
        harness: kind,
        model: applied.model.clone(),
    })?;
    Ok(Started {
        session,
        applied,
        _token: token,
    })
}

/// Plays the chat to its end. The messages nobody read stay in the journal for the next one.
async fn run_chat(
    services: Weak<Services>,
    ctx: Arc<ChatCtx>,
    first: Started,
    sign_ins: u64,
    resume: Option<String>,
    opening: Option<Outgoing>,
) {
    if let Err(e) = play_sessions(&services, &ctx, first, sign_ins, resume, opening).await {
        tracing::error!(chat = %ctx.spec.chat, error = %e, "chat session failed");
        ctx.error(format!("the chat session ended: {e}"));
    }
    ctx.inbox.close();
    ctx.withdraw_requests();
    if let Some(services) = services.upgrade() {
        let mut live = lock(&services.chats.live);
        if live
            .get(&ctx.spec.chat)
            .is_some_and(|c| Arc::ptr_eq(c, &ctx))
        {
            live.remove(&ctx.spec.chat);
        }
    }
    ctx.ended.send_replace(true);
}

async fn play_sessions(
    services: &Weak<Services>,
    ctx: &ChatCtx,
    first: Started,
    mut sign_ins: u64,
    mut session_id: Option<String>,
    mut opening: Option<Outgoing>,
) -> Result<(), EngineError> {
    let kind = ctx.spec.agent.harness;
    let mut started = first;
    loop {
        let applied = std::mem::take(&mut started.applied);
        let session = started.session.as_mut();
        let end = play(ctx, session, &mut session_id, applied, opening.take()).await;
        ctx.inbox.end_turn();
        if !matches!(end, Ok(End::Reopen(_) | End::SignedOut(_))) {
            // A message written from now on starts the chat again.
            ctx.inbox.close();
        }
        if let Err(e) = started.session.stop().await {
            tracing::debug!(chat = %ctx.spec.chat, error = %e, "stopping the chat session");
        }
        let next = match end? {
            End::Over => return Ok(()),
            End::Reopen(next) => next,
            End::SignedOut(unanswered) => {
                ctx.append(ExecutionEvent::AgentSignedOut {
                    step: step(),
                    agent: CHAT_AGENT.to_owned(),
                    text: unanswered.message().text,
                    attachments: unanswered.all_attachments(),
                })?;
                let Some(services) = services.upgrade() else {
                    return Ok(());
                };
                lock(&ctx.state).signed_out = true;
                let signed_in = tokio::select! {
                    () = services.sign_in.wait(kind, sign_ins) => true,
                    () = ctx.stop.notified() => false,
                };
                lock(&ctx.state).signed_out = false;
                if !signed_in {
                    return Ok(());
                }
                unanswered.with(ctx.inbox.take_call())
            }
        };
        let Some(services) = services.upgrade() else {
            return Ok(());
        };
        sign_ins = services.sign_in.count(kind);
        started = start_session(&services, ctx, session_id.clone()).await?;
        opening = Some(next);
    }
}
