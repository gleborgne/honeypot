//! The sessions of a live chat: the first one, those that resume it, its end.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

use honeypot_core::projection::{AccountInUse, AccountsInUse};
use honeypot_core::sent::sent_in_run;
use honeypot_core::{ContextUse, EventEnvelope, ExecutionEvent, HarnessKind, projection};
use honeypot_harness::{HarnessSession, LiveSettings, SessionSpec, UserMessage};
use honeypot_mcp::{
    CallerIdentity, Role as McpRole, TOKEN_ENV_VAR, acp_mcp_server, claude_long_wait_env,
    claude_mcp_config,
};
use honeypot_store::EventLog;
use tokio::sync::{Notify, watch};

use crate::accounts::{Working, key_of};
use crate::error::EngineError;
use crate::execution::agent::{TokenGuard, effort_name, skill_sources};
use crate::execution::ctx::Services;
use crate::handover;
use crate::mailbox::{InboxMessage, Mailbox};
use crate::messages::{LiveSession, load_images};
use crate::scheduler::QuotaKey;
use crate::sync::lock;
use crate::turns::{ContextMeter, Outgoing, wanted};
use crate::unread::Sent;
use crate::{ENV_AGENT, ENV_AGENT_ID, ENV_EXECUTION, ENV_MCP_URL, ENV_ROLE, ENV_STEP};

use super::turn::{End, SessionStart, play};
use super::{CHAT_AGENT, CHAT_STEP, ChatCtx, ChatSpec, State, step};

/// A started session, with the settings it runs with.
struct Started {
    session: Box<dyn HarnessSession>,
    applied: LiveSettings,
    account: Working,
    /// Sign-ins to the account before it started: one that comes after counts.
    sign_ins: u64,
    /// Its conversation comes from another account.
    carried: bool,
    /// To tell it first: its conversation could not follow.
    note: Option<Outgoing>,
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

/// Starts the chat where its journal left it: what waited still waits, and what a harness
/// signed out, or without credit, left without an answer is said again.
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
        sent: Mutex::new(
            (existing.iter())
                .filter_map(|e| sent_in_run(&e.event).map(str::to_owned))
                .collect(),
        ),
        log: Mutex::new(log),
        events: services.chats.events.clone(),
        typing: Arc::clone(&services.typing),
        typed: services.chats.typed.clone(),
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
            pinned: AccountsInUse::of(&existing).get(kind).cloned(),
            out_of_credit: false,
        }),
        pending: Mutex::default(),
        stop: Notify::new(),
        accounts: services.account_host(),
        ended: watch::Sender::new(false),
        spec,
    });
    let mut session_id = resume;
    let mut kept = session_id.is_some().then(|| {
        key_of(
            kind,
            projection::session_account(&existing, CHAT_AGENT).as_ref(),
        )
    });
    let first = start_session(services, &ctx, &mut session_id, &mut kept, &[]).await?;
    lock(&services.chats.live).insert(ctx.spec.chat.clone(), Arc::clone(&ctx));
    tokio::spawn(run_chat(
        Arc::downgrade(services),
        Arc::clone(&ctx),
        first,
        Conversation { session_id, kept },
        opening,
    ));
    Ok(ctx)
}

/// The conversation of the chat with its harness.
struct Conversation {
    session_id: Option<String>,
    /// The account it is kept under.
    kept: Option<QuotaKey>,
}

/// Starts a session under the account of the chat, with its conversation when it can follow
/// there. `told`: the messages it is about to get.
async fn start_session(
    services: &Services,
    ctx: &ChatCtx,
    session_id: &mut Option<String>,
    kept: &mut Option<QuotaKey>,
    told: &[String],
) -> Result<Started, EngineError> {
    let account = services.settled_account(ctx)?;
    let from = kept
        .replace(account.key.clone())
        .filter(|from| *from != account.key);
    if let (Some(session), Some(from)) = (session_id.as_ref(), from) {
        if services.carry(session, &from, &account.key).await {
            match open_session(services, ctx, session_id.clone(), &account, false).await {
                Ok(started) => {
                    return Ok(Started {
                        carried: true,
                        ..started
                    });
                }
                Err(e) => {
                    tracing::warn!(chat = %ctx.spec.chat, error = %e, "the conversation did not follow");
                }
            }
        }
        *session_id = None;
        return hand_over(services, ctx, &account, told).await;
    }
    open_session(services, ctx, session_id.clone(), &account, false).await
}

/// A new session that takes over from a conversation left under another account.
async fn hand_over(
    services: &Services,
    ctx: &ChatCtx,
    account: &Working,
    told: &[String],
) -> Result<Started, EngineError> {
    let path = services
        .layout
        .chat_events(&ctx.spec.project, &ctx.spec.chat);
    let events = honeypot_store::read_from::<ExecutionEvent>(&path, 0)?;
    let note = handover::note(&events, CHAT_AGENT, told);
    let started = open_session(services, ctx, None, account, true).await?;
    Ok(Started {
        note: Some(Outgoing::text(note)),
        ..started
    })
}

/// The repositories, and the files the user shares with every agent of the project.
fn folders(services: &Services, spec: &ChatSpec) -> Vec<std::path::PathBuf> {
    let mut out = spec.repos.clone();
    let shared = services.layout.project_files(&spec.project);
    if shared.is_dir() {
        out.push(shared);
    }
    out
}

/// The instructions of the agent, then the memory of the project.
fn instructions(services: &Services, spec: &ChatSpec) -> Option<String> {
    let memory = services
        .task_host()
        .map(|host| host.memory_index(&spec.project))
        .filter(|memory| !memory.is_empty());
    match (spec.agent.instructions.clone(), memory) {
        (Some(own), Some(memory)) => Some(format!("{own}\n\n{memory}")),
        (own, memory) => own.or(memory),
    }
}

async fn open_session(
    services: &Services,
    ctx: &ChatCtx,
    resume: Option<String>,
    account: &Working,
    handover: bool,
) -> Result<Started, EngineError> {
    let sign_ins = services.sign_in.count(&account.key);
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
    env.extend(account.env.clone());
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
        additional_dirs: folders(services, spec),
        command: agent.command.clone(),
        model: applied.model.clone(),
        effort: applied.effort.clone(),
        system_prompt: instructions(services, spec),
        mcp_config,
        other_account: account.switched && resume.is_some(),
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
        read_only: spec.read_only,
        codex_full_access: None,
        suggests: true,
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
        state.pinned.get_or_insert_with(|| AccountInUse {
            harness: kind,
            account: account.named.clone(),
            switched: false,
        });
    }
    ctx.append(ExecutionEvent::AgentSessionStarted {
        step: step(),
        agent: CHAT_AGENT.to_owned(),
        name: agent.name.clone(),
        harness: kind,
        model: applied.model.clone(),
        account: account.named.clone(),
        handover,
    })?;
    Ok(Started {
        session,
        applied,
        account: account.clone(),
        sign_ins,
        carried: false,
        note: None,
        _token: token,
    })
}

/// Plays the chat to its end. The messages nobody read stay in the journal for the next one.
async fn run_chat(
    services: Weak<Services>,
    ctx: Arc<ChatCtx>,
    first: Started,
    conversation: Conversation,
    opening: Option<Outgoing>,
) {
    if let Err(e) = play_sessions(&services, &ctx, first, conversation, opening).await {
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
    conversation: Conversation,
    mut opening: Option<Outgoing>,
) -> Result<(), EngineError> {
    let Conversation {
        mut session_id,
        mut kept,
    } = conversation;
    let mut started = first;
    loop {
        let end = play(
            ctx,
            started.session.as_mut(),
            &mut session_id,
            SessionStart {
                applied: std::mem::take(&mut started.applied),
                account: &started.account.key,
                carried: started.carried,
                note: started.note.take(),
                opening: opening.take(),
            },
        )
        .await;
        ctx.inbox.end_turn();
        if matches!(end, Ok(End::Over) | Err(_)) {
            // A message written from now on starts the chat again.
            ctx.inbox.close();
        }
        if let Err(e) = started.session.stop().await {
            tracing::debug!(chat = %ctx.spec.chat, error = %e, "stopping the chat session");
        }
        let account = started.account.clone();
        let mut lost = false;
        let next = match end? {
            End::Over => return Ok(()),
            End::Reopen(next) => next,
            End::Lost(next) => {
                lost = true;
                next
            }
            End::Exhausted(unanswered) => {
                let Some(services) = services.upgrade() else {
                    return Ok(());
                };
                if !services.chat_credit(ctx, &account, &unanswered).await? {
                    return Ok(());
                }
                unanswered.with(ctx.inbox.take_call())
            }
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
                    () = services.sign_in.wait(&account.key, started.sign_ins) => true,
                    () = services.chat_left(ctx, &account.key) => true,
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
        let told: Vec<String> = next.humans.iter().map(|m| m.id.clone()).collect();
        started = if lost {
            session_id = None;
            hand_over(&services, ctx, &account, &told).await?
        } else {
            start_session(&services, ctx, &mut session_id, &mut kept, &told).await?
        };
        opening = Some(next);
    }
}
