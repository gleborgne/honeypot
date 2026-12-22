//! Agent sessions: the `agent` and `supervised` steps, sub-agents, and the quota
//! fallback.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use honeypot_config::resolve::{ResolvedAgent, ResolvedAgentStep, ResolvedSupervisedStep};
use honeypot_core::{
    ExecutionEvent, ExecutionStatus, HarnessKind, HumanAnswer, PermissionDecision, Progress, StepId,
};
use honeypot_harness::{
    HarnessEvent, HarnessSession, MidTurn, SessionSpec, SkillSource, UserMessage,
};
use honeypot_mcp::{
    CallerIdentity, SessionRegistry, SessionToken, TOKEN_ENV_VAR, acp_mcp_server,
    claude_long_wait_env, claude_mcp_config,
};
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;

use crate::artifacts::{HUMAN_FEEDBACK_MD, TASK_MD};
use crate::error::EngineError;
use crate::events::EngineEvent;
use crate::mcp::{answer_text, mcp_role};
use crate::messages::{InboxMessage, LiveSession, journal_output};
use crate::scheduler::{AgentRequest, QuotaKey, WaitReason};
use crate::slot::AgentSlot;
use crate::sync::lock;
use crate::tools::{
    AgentId, AgentStatus, Role, SubAgentResult, ToolError, ToolRequest, engine_tool_name,
};

use super::ctx::{ExecutionCtx, NewAgent, ParkedRequest, Registered, Scope, min_limit};
use super::flow::{StepFail, StepOutcome, StepResult};
use super::restart::{self, Restart};
use super::team::{Crew, Ending, Grant, Team};
use super::{ENV_AGENT, ENV_AGENT_ID, ENV_EXECUTION, ENV_MCP_URL, ENV_ROLE, ENV_STEP};

/// One agent run: a session that plays its first turn, then one more each time it is woken
/// up.
pub(crate) struct AgentRun {
    pub id: AgentId,
    pub slot: Arc<AgentSlot>,
    pub team: Arc<Team>,
    pub agent: ResolvedAgent,
    pub step: StepId,
    pub role: Role,
    pub workdir: PathBuf,
    pub prompt: String,
    /// Artifacts the step expects.
    pub outputs: Vec<String>,
    pub reminder: Reminder,
    /// It goes on after a restart of the service (taken by its first session).
    pub restart: Option<Restart>,
    /// It said or did something since this service runs it.
    pub heard: AtomicBool,
}

/// The one reminder an agent gets when it stops before the end of its work.
#[derive(Debug, Default)]
pub(crate) struct Reminder(Mutex<Option<Option<String>>>);

impl Reminder {
    fn is_sent(&self) -> bool {
        lock(&self.0).is_some()
    }

    /// `report`: the last message of the agent, before the reminder.
    fn sent(&self, report: Option<String>) {
        *lock(&self.0) = Some(report);
    }

    /// The work was over before the reminder: whatever happens after it only adds to the
    /// report.
    fn settle(&self, attempt: Attempt) -> Attempt {
        let Some(report) = lock(&self.0).take() else {
            return attempt;
        };
        let after = match attempt {
            Attempt::Completed(message) => message,
            Attempt::Failed(_) | Attempt::Quota => None,
        };
        let parts: Vec<String> = report.into_iter().chain(after).collect();
        Attempt::Completed((!parts.is_empty()).then(|| parts.join("\n\n")))
    }
}

pub(crate) enum AgentOutcome {
    /// The turn completed; last complete message of the agent.
    Completed(Option<String>),
    Failed(String),
}

enum Attempt {
    Completed(Option<String>),
    Failed(String),
    Quota,
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::StepAgent => "step_agent",
        Role::Supervisor => "supervisor",
        Role::SubAgent => "sub_agent",
    }
}

pub(crate) fn effort_name(agent: &ResolvedAgent) -> Option<String> {
    agent
        .effort
        .and_then(|e| serde_json::to_value(e).ok())
        .and_then(|v| v.as_str().map(str::to_owned))
}

/// Runs the agent until its turn completes or fails. On an exhausted quota, the
/// fallback agent takes over (from the step checkpoint `restore`, if any); with
/// no fallback, the execution pauses until the quota comes back.
pub(crate) async fn run_with_fallback(
    ctx: &Arc<ExecutionCtx>,
    run: &mut AgentRun,
    restore: Option<&StepId>,
) -> Result<AgentOutcome, EngineError> {
    let mut restart = run.restart.take();
    loop {
        let resumed = restart.clone().filter(|r| r.session.is_some());
        match attempt(ctx, run, restart.take()).await? {
            Attempt::Completed(message) => return Ok(AgentOutcome::Completed(message)),
            Attempt::Failed(reason) => match resumed {
                // The harness does not find the session any more: start the work again,
                // knowing that a part of it is done.
                Some(lost) if !run.heard.load(Ordering::SeqCst) => {
                    tracing::warn!(agent = %run.id, reason, "cannot resume the session");
                    restart = Some(Restart {
                        session: None,
                        asleep: false,
                        ..lost
                    });
                    continue;
                }
                _ => return Ok(AgentOutcome::Failed(reason)),
            },
            Attempt::Quota => {}
        }
        let kind = run.agent.harness;
        ctx.services.quota.pause(kind);
        match run.agent.fallback.as_deref().cloned() {
            Some(fallback) => {
                // Same harness: keep scheduling it (the fallback may use another model).
                if fallback.harness != kind {
                    ctx.services.scheduler.pause_quota(QuotaKey::harness(kind));
                }
                if let Some(step) = restore
                    && !ctx.rollback_blocked()
                {
                    ctx.restore(step)?;
                }
                ctx.set_step(
                    &run.step,
                    honeypot_core::StepState::Running,
                    Some(format!(
                        "quota exhausted on {kind}: fallback to agent {}",
                        fallback.name
                    )),
                )?;
                ctx.with_agent(&run.id, |e| e.info.name = fallback.name.clone());
                run.agent = fallback;
            }
            None => {
                ctx.services.scheduler.pause_quota(QuotaKey::harness(kind));
                ctx.set_status(
                    ExecutionStatus::PausedQuota,
                    Some(format!("quota exhausted on {kind}")),
                )?;
                ctx.services.quota.wait_restored(kind).await;
                ctx.set_status(ctx.active_status(), None)?;
                if let Some(step) = restore
                    && !ctx.rollback_blocked()
                {
                    ctx.restore(step)?;
                }
            }
        }
    }
}

/// The human messages of an agent, whether a session runs or not.
struct Inbox {
    rx: mpsc::UnboundedReceiver<InboxMessage>,
    /// Waiting for the next turn.
    held: Vec<InboxMessage>,
}

impl Inbox {
    fn pull(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            self.held.push(message);
        }
    }

    /// `text` and what is held, as one message, with the ids of the human messages in it.
    fn take_with(&mut self, text: Option<String>) -> (UserMessage, Vec<String>) {
        let ids = self.held.iter().map(|m| m.id.clone()).collect();
        let messages = self.held.drain(..).map(|m| m.message);
        let merged = UserMessage::merge(text.map(UserMessage::text).into_iter().chain(messages));
        (merged, ids)
    }
}

/// The first message of a session.
struct Opening {
    /// Session to go on with. `None`: a new one.
    resume: Option<String>,
    message: UserMessage,
    /// The human messages in it.
    delivers: Vec<String>,
    /// Last message of the agent in its previous sessions.
    last_message: Option<String>,
}

/// What an agent does next.
enum Next {
    Open(Opening),
    /// It sleeps without a process until its agents have finished.
    Doze {
        session: String,
        /// To tell it when it wakes up.
        note: Option<String>,
        last_message: Option<String>,
    },
}

/// What an agent reads first after a restart of the service.
fn after_restart(run: &AgentRun, restart: Restart, inbox: &mut Inbox) -> Next {
    inbox.held = restart.messages;
    let Some(session) = restart.session else {
        let note = format!(
            "{}\n\n## After a restart\n\nYou had started this work when the HoneyPot service \
             restarted, and your conversation is lost. Look first at what is already done: \
             files, documents, artifacts.\n{}",
            run.prompt.trim_end(),
            restart.facts
        );
        let (message, delivers) = inbox.take_with(Some(note));
        return Next::Open(Opening {
            resume: None,
            message,
            delivers,
            last_message: None,
        });
    };
    if restart.asleep {
        return Next::Doze {
            session,
            note: Some(
                "The HoneyPot service restarted while you were waiting. Claim again the files \
                 you were working on, if any."
                    .to_owned(),
            ),
            last_message: None,
        };
    }
    let note = format!(
        "The HoneyPot service stopped and has just restarted. Your conversation goes on where \
         it stopped, and the files are as they were. What you were doing may be half done: \
         check before you do it again. A question you had asked was withdrawn: ask it again if \
         you still need the answer. Claim again the files you were working on, if any.\n{}",
        restart.facts
    );
    let (message, delivers) = inbox.take_with(Some(note));
    Next::Open(Opening {
        resume: Some(session),
        message,
        delivers,
        last_message: None,
    })
}

/// How one session ended.
enum Turn {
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
}

/// Revokes the MCP token of a session when the session ends (or is dropped).
pub(crate) struct TokenGuard {
    pub registry: SessionRegistry,
    pub token: SessionToken,
}

impl Drop for TokenGuard {
    fn drop(&mut self) {
        self.registry.revoke(&self.token);
    }
}

/// Registers an MCP session token for this session (when the engine runs the
/// server and the harness reaches tools over MCP) and returns the
/// harness-specific MCP configuration. Fills `env` with the token and the URL.
fn mcp_session(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    bridged: bool,
    env: &mut BTreeMap<String, String>,
) -> (Option<serde_json::Value>, Option<TokenGuard>) {
    let Some(link) = ctx.services.mcp.as_ref().filter(|_| !bridged) else {
        return (None, None);
    };
    let token = link.registry.register(CallerIdentity {
        project: ctx.project.to_string(),
        execution: ctx.id.to_string(),
        task: Some(ctx.task.id.to_string()),
        step: Some(run.step.to_string()),
        agent: run.id.to_string(),
        role: mcp_role(run.role),
    });
    env.insert(TOKEN_ENV_VAR.to_owned(), token.expose().to_owned());
    env.insert(ENV_MCP_URL.to_owned(), link.url.clone());
    let config = match run.agent.harness {
        // ACP connectors (`session/new`): an `mcpServers` array.
        HarnessKind::Codex | HarnessKind::Antigravity => serde_json::json!({
            "mcpServers": [acp_mcp_server(&link.url, &token)]
        }),
        // Claude Code `--mcp-config` (also the default shape for other harnesses).
        _ => claude_mcp_config(&link.url, &token),
    };
    if run.agent.harness == HarnessKind::Claude {
        // Long tool waits (`ask_human`, permissions, `wait_agent`): see
        // `honeypot_mcp::LONG_TOOL_TIMEOUT_MS`.
        for (key, value) in claude_long_wait_env() {
            env.insert(key.to_owned(), value);
        }
    }
    let guard = TokenGuard {
        registry: link.registry.clone(),
        token,
    };
    (Some(config), Some(guard))
}

/// The agent's private session directory (§4): `runs/<execution>/sessions/<agent>/` in the
/// task's folder, never in a repository nor in the user's home folder. The connector
/// creates it if it has something to place there (skills…).
fn session_dir(ctx: &ExecutionCtx, run: &AgentRun) -> PathBuf {
    ctx.folder.run_sessions(&ctx.id).join(run.id.as_str())
}

fn remove_session_dir(dir: &std::path::Path) {
    if dir.exists()
        && let Err(e) = std::fs::remove_dir_all(dir)
    {
        tracing::debug!(dir = %dir.display(), error = %e, "removing a session directory");
    }
}

/// The skills of the agent, with their source folders (resolved from the root folder).
pub(crate) fn skill_sources(agent: &ResolvedAgent) -> Vec<SkillSource> {
    agent
        .skills
        .iter()
        .filter_map(|name| {
            let dir = agent.skill_dirs.get(name)?;
            Some(SkillSource {
                name: name.clone(),
                dir: dir.clone(),
            })
        })
        .collect()
}

/// The prompt that resumes a parked session.
fn resume_prompt(answers: &[(String, HumanAnswer)]) -> String {
    let mut out = String::from(
        "While you waited for the human, your session was paused. The human has now \
         answered; continue your work with these answers.\n",
    );
    for (question, answer) in answers {
        out.push_str(&format!(
            "\nQuestion: {question}\nAnswer: {}\n",
            answer_text(answer)
        ));
    }
    out
}

/// While no process runs, human messages wait for the next session.
fn hold_messages(ctx: &ExecutionCtx, run: &AgentRun, tx: &mpsc::UnboundedSender<InboxMessage>) {
    ctx.with_agent(&run.id, |e| match &mut e.live {
        Some(live) => live.mid_turn = MidTurn::Queue,
        None => {
            e.live = Some(LiveSession {
                inbox: tx.clone(),
                mid_turn: MidTurn::Queue,
                accepts_images: true,
            });
        }
    });
}

async fn attempt(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    restart: Option<Restart>,
) -> Result<Attempt, EngineError> {
    let (tx, rx) = mpsc::unbounded_channel();
    let mut inbox = Inbox {
        rx,
        held: Vec::new(),
    };
    let first = match restart {
        Some(restart) => after_restart(run, restart, &mut inbox),
        None => Next::Open(Opening {
            resume: None,
            message: UserMessage::text(run.prompt.clone()),
            delivers: Vec::new(),
            last_message: None,
        }),
    };
    let result = play_sessions(ctx, run, first, &tx, &mut inbox).await;
    ctx.with_agent(&run.id, |e| e.live = None);
    inbox.rx.close();
    inbox.pull();
    for late in inbox.held {
        ctx.append(ExecutionEvent::AgentError {
            step: run.step.clone(),
            agent: run.id.to_string(),
            message: format!(
                "message {} was not delivered: the agent finished its turn",
                late.id
            ),
        })?;
    }
    result.map(|attempt| run.reminder.settle(attempt))
}

async fn play_sessions(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    first: Next,
    tx: &mpsc::UnboundedSender<InboxMessage>,
    inbox: &mut Inbox,
) -> Result<Attempt, EngineError> {
    let kind = run.agent.harness;
    let Some(harness) = ctx.services.harnesses.get(kind) else {
        return Ok(Attempt::Failed(format!("no harness registered for {kind}")));
    };
    let bridged = ctx.services.harnesses.bridges_tools(kind);
    ctx.with_agent(&run.id, |e| {
        e.permissions = run.agent.permissions.clone();
        e.grant = Some(Grant::of(&run.agent));
    });
    let mut next = first;
    loop {
        let opening = match next {
            Next::Open(opening) => opening,
            Next::Doze {
                session,
                note,
                mut last_message,
            } => {
                hold_messages(ctx, run, tx);
                nap(ctx, run, inbox).await;
                inbox.pull();
                let news = ctx.wake_prompt(&run.id, &run.team);
                match next_turn(ctx, run, inbox, news, &mut last_message).await {
                    None => return Ok(Attempt::Completed(last_message)),
                    Some((message, delivers)) => Opening {
                        resume: Some(session),
                        message: UserMessage::merge(
                            note.map(UserMessage::text).into_iter().chain([message]),
                        ),
                        delivers,
                        last_message,
                    },
                }
            }
        };
        ctx.set_agent_status(&run.id, AgentStatus::Queued);
        let request = AgentRequest::new(ctx.project.clone(), QuotaKey::harness(kind))
            .with_execution(ctx.id.clone())
            .with_task(ctx.task.id.clone())
            .with_step(run.step.clone());
        // Nothing new starts while the human holds the execution (a slot granted
        // meanwhile goes back).
        let permit = loop {
            ctx.wait_resumed().await;
            let permit = ctx.services.scheduler.acquire(request.clone()).await;
            if !ctx.control.is_paused() {
                break permit;
            }
        };
        run.slot.set(permit).await;
        ctx.set_agent_status(&run.id, AgentStatus::Running);

        let mut env = BTreeMap::from([
            (ENV_EXECUTION.to_owned(), ctx.id.to_string()),
            (ENV_AGENT_ID.to_owned(), run.id.to_string()),
            (ENV_AGENT.to_owned(), run.agent.name.clone()),
            (ENV_STEP.to_owned(), run.step.to_string()),
            (ENV_ROLE.to_owned(), role_name(run.role).to_owned()),
        ]);
        let (mcp_config, token) = mcp_session(ctx, run, bridged, &mut env);
        // The agent's own git commands need `core.longpaths` on Windows too.
        crate::git_env::add_platform_git_config(&mut env);
        // The other repositories, then what it only reads (writing there is denied by the
        // policy): the artifacts folder, so it reads its inputs (`task.md`, `plan.md`…)
        // without a permission prompt, and the repositories outside its worktree.
        let (write, read) = ctx.dirs_of(&run.id).unwrap_or_default();
        let additional_dirs: Vec<PathBuf> = write
            .into_iter()
            .filter(|d| *d != run.workdir)
            .chain(read.into_iter().filter(|d| d.is_dir()))
            .collect();
        let session_dir = session_dir(ctx, run);
        let spec = SessionSpec {
            workdir: run.workdir.clone(),
            additional_dirs,
            model: run.agent.model.clone(),
            effort: effort_name(&run.agent),
            system_prompt: run.agent.instructions.clone(),
            mcp_config,
            resume: opening.resume.clone(),
            env,
            user_settings: run.agent.user_settings,
            session_dir: Some(session_dir.clone()),
            skills: skill_sources(&run.agent),
            mcp_servers: run.agent.mcp_servers.clone(),
            tools: run.agent.tools.clone(),
        };
        let result = match harness.start(spec).await {
            Ok(mut session) => {
                ctx.with_agent(&run.id, |e| {
                    e.live = Some(LiveSession {
                        inbox: tx.clone(),
                        mid_turn: session.mid_turn(),
                        accepts_images: session.accepts_images(),
                    });
                });
                let result = match ctx.append(ExecutionEvent::AgentSessionStarted {
                    step: run.step.clone(),
                    agent: run.id.to_string(),
                    name: run.agent.name.clone(),
                    harness: kind,
                    model: run.agent.model.clone(),
                }) {
                    Ok(()) => play_turn(ctx, run, session.as_mut(), bridged, opening, inbox).await,
                    Err(e) => Err(e),
                };
                match &result {
                    Ok(Turn::Asleep { .. } | Turn::Parked { .. }) => hold_messages(ctx, run, tx),
                    // Over: a message written from now on is refused.
                    _ => {
                        ctx.with_agent(&run.id, |e| e.live = None);
                    }
                }
                if let Err(e) = session.stop().await {
                    tracing::debug!(agent = %run.id, error = %e, "stopping the session");
                }
                result
            }
            Err(e) => Ok(Turn::End(Attempt::Failed(format!(
                "cannot start the session: {e}"
            )))),
        };
        // The session is over: its token no longer opens the MCP server, and what the
        // connector placed for it (skills…) goes away. A resumed session gets a fresh copy.
        drop(token);
        remove_session_dir(&session_dir);
        run.slot.release().await;
        let (session, parked, previous, last_message) = match result? {
            Turn::End(attempt) => return Ok(attempt),
            Turn::Asleep {
                session,
                last_message,
            } => {
                tracing::info!(agent = %run.id, "process stopped until its agents have finished");
                next = Next::Doze {
                    session,
                    note: None,
                    last_message,
                };
                continue;
            }
            Turn::Parked {
                session,
                parked,
                previous,
                last_message,
            } => (session, parked, previous, last_message),
        };
        // The process is stopped: its pending calls are gone with it.
        drop(previous);
        tracing::info!(agent = %run.id, "agent parked until the human answers");
        let mut answers = Vec::new();
        for p in parked {
            match p.answer.await {
                Ok(answer) => answers.push((p.prompt, answer)),
                Err(_) => {
                    return Ok(Attempt::Failed(format!(
                        "request {} was dropped while the agent was parked",
                        p.request
                    )));
                }
            }
        }
        inbox.pull();
        let (message, delivers) = inbox.take_with(Some(resume_prompt(&answers)));
        next = Next::Open(Opening {
            resume: Some(session),
            message,
            delivers,
            last_message,
        });
    }
}

/// Resolves when the agent has been waiting on its own `ask_human` for longer
/// than the scheduler's long-wait delay (`SchedulerLimits::long_wait_after`).
async fn long_human_wait(ctx: &ExecutionCtx, run: &AgentRun) {
    loop {
        let delay = ctx
            .services
            .scheduler
            .inspect(|s| s.limits().long_wait_after);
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

/// A human message that reached the inbox during a turn: sent at once when the harness
/// takes input mid-turn, otherwise held for the turn end.
async fn take_human_message(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    session: &mut dyn HarnessSession,
    message: InboxMessage,
    held: &mut Vec<InboxMessage>,
) -> Result<(), EngineError> {
    match session.mid_turn() {
        MidTurn::Queue => held.push(message),
        MidTurn::Deliver => {
            if let Err(e) = session.send(message.message).await {
                ctx.append(ExecutionEvent::AgentError {
                    step: run.step.clone(),
                    agent: run.id.to_string(),
                    message: format!("cannot deliver message {}: {e}", message.id),
                })?;
            }
        }
    }
    Ok(())
}

async fn play_turn(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    session: &mut dyn HarnessSession,
    bridged: bool,
    opening: Opening,
    inbox: &mut Inbox,
) -> Result<Turn, EngineError> {
    if let Err(e) = session.send(opening.message).await {
        return Ok(Turn::End(Attempt::Failed(format!(
            "cannot send the prompt: {e}"
        ))));
    }
    delivered(ctx, run, opening.delivers)?;
    let agent = run.id.to_string();
    let mut last_message = opening.last_message;
    // Known by the harness of this session, once it told it.
    let mut session_id: Option<String> = None;
    loop {
        // Only MCP sessions with a known id can be parked: their tool calls run
        // outside the event stream, and resuming needs the id.
        let parkable = !bridged && session_id.is_some();
        // Biased: a human message waiting is handed over before the next agent event, so
        // a harness that takes input mid-turn reads it in the running turn.
        let event = tokio::select! {
            biased;
            Some(message) = inbox.rx.recv() => {
                take_human_message(ctx, run, session, message, &mut inbox.held).await?;
                continue;
            }
            event = session.next_event() => event,
            () = long_human_wait(ctx, run), if parkable => {
                let (parked, previous) = ctx.park_human_requests(&run.id);
                if let (false, Some(session)) = (parked.is_empty(), session_id.clone()) {
                    return Ok(Turn::Parked { session, parked, previous, last_message });
                }
                continue;
            }
        };
        let Some(event) = event else {
            return Ok(Turn::End(Attempt::Failed(
                "the session ended before completing its turn".to_owned(),
            )));
        };
        if matches!(
            event,
            HarnessEvent::Message { .. }
                | HarnessEvent::ToolCall { .. }
                | HarnessEvent::TurnCompleted { .. }
        ) {
            run.heard.store(true, Ordering::SeqCst);
        }
        match event {
            HarnessEvent::SessionStarted { session_id: id } => {
                if session_id.as_ref() != Some(&id) {
                    if opening.resume.as_ref() != Some(&id) {
                        ctx.append(ExecutionEvent::HarnessSessionId {
                            step: run.step.clone(),
                            agent: agent.clone(),
                            session_id: id.clone(),
                        })?;
                    }
                    session_id = Some(id);
                }
            }
            HarnessEvent::Plan { steps } => {
                if let Some(progress) = Progress::of_steps(steps) {
                    ctx.set_agent_progress(&run.id, progress)?;
                }
            }
            HarnessEvent::ToolResult {
                id,
                output,
                is_error,
            } => ctx.append(ExecutionEvent::ToolResult {
                step: run.step.clone(),
                agent: agent.clone(),
                call_id: id,
                output: journal_output(output),
                is_error,
            })?,
            HarnessEvent::MessageDelta { text } => ctx.emit(EngineEvent::Delta {
                execution: ctx.id.clone(),
                step: run.step.clone(),
                agent: agent.clone(),
                text,
            }),
            HarnessEvent::Message { text } => {
                ctx.append(ExecutionEvent::AgentMessage {
                    step: run.step.clone(),
                    agent: agent.clone(),
                    text: text.clone(),
                })?;
                last_message = Some(text);
            }
            HarnessEvent::ToolCall { id, name, input } => {
                ctx.append(ExecutionEvent::ToolCall {
                    step: run.step.clone(),
                    agent: agent.clone(),
                    tool: name.clone(),
                    input: input.clone(),
                    call_id: (!id.is_empty()).then_some(id),
                })?;
                if bridged && engine_tool_name(&name).is_some() {
                    let outcome = match ToolRequest::from_call(&name, input) {
                        Ok(request) => crate::tools::dispatch(ctx, &run.id, request).await,
                        Err(e) => Err(e),
                    };
                    if let Err(e) = outcome {
                        log_tool_error(run, &name, &e);
                    }
                }
            }
            HarnessEvent::PermissionRequested {
                request_id,
                tool,
                input,
            } => {
                let decision = ctx
                    .ask_permission(&run.step, &agent, &tool, input, Some(&run.slot))
                    .await?;
                let decision = match decision {
                    PermissionDecision::AllowOnce
                    | PermissionDecision::AllowAlwaysProject
                    | PermissionDecision::AllowAlwaysAgent => {
                        honeypot_harness::PermissionDecision::Allow
                    }
                    PermissionDecision::Deny => honeypot_harness::PermissionDecision::Deny,
                };
                if let Err(e) = session.answer_permission(&request_id, decision).await {
                    return Ok(Turn::End(Attempt::Failed(format!(
                        "cannot answer the permission: {e}"
                    ))));
                }
            }
            HarnessEvent::TurnCompleted { .. } => {
                ctx.append(ExecutionEvent::AgentTurnCompleted {
                    step: run.step.clone(),
                    agent: agent.clone(),
                })?;
                inbox.pull();
                let news = if inbox.held.is_empty() {
                    match sleep_until_news(ctx, run, inbox, parkable).await {
                        Sleep::News(news) => news,
                        Sleep::Long => {
                            let session = session_id.unwrap_or_default();
                            return Ok(Turn::Asleep {
                                session,
                                last_message,
                            });
                        }
                    }
                } else {
                    None
                };
                let Some((message, delivers)) =
                    next_turn(ctx, run, inbox, news, &mut last_message).await
                else {
                    return Ok(Turn::End(Attempt::Completed(last_message)));
                };
                if let Err(e) = session.send(message).await {
                    return Ok(Turn::End(Attempt::Failed(format!(
                        "cannot start another turn: {e}"
                    ))));
                }
                delivered(ctx, run, delivers)?;
            }
            HarnessEvent::QuotaExhausted { .. } => return Ok(Turn::End(Attempt::Quota)),
            HarnessEvent::Error { message } => {
                ctx.append(ExecutionEvent::AgentError {
                    step: run.step.clone(),
                    agent: agent.clone(),
                    message: message.clone(),
                })?;
                return Ok(Turn::End(Attempt::Failed(message)));
            }
            HarnessEvent::Exited { code } => {
                let message = format!("the harness exited during the turn (code {code:?})");
                ctx.append(ExecutionEvent::AgentError {
                    step: run.step.clone(),
                    agent: agent.clone(),
                    message: message.clone(),
                })?;
                return Ok(Turn::End(Attempt::Failed(message)));
            }
        }
    }
}

/// Journals that the agent received these human messages.
fn delivered(ctx: &ExecutionCtx, run: &AgentRun, messages: Vec<String>) -> Result<(), EngineError> {
    for message in messages {
        ctx.append(ExecutionEvent::HumanMessageDelivered {
            step: run.step.clone(),
            agent: run.id.to_string(),
            message,
        })?;
    }
    Ok(())
}

/// The message of the next turn: `news`, what the human wrote meanwhile, or a reminder of
/// what is left to do (once). `None`: the agent is finished.
async fn next_turn(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    inbox: &mut Inbox,
    mut news: Option<String>,
    last_message: &mut Option<String>,
) -> Option<(UserMessage, Vec<String>)> {
    if inbox.held.is_empty() && news.is_none() && !run.reminder.is_sent() {
        news = reminder_of(ctx, run).await;
        if news.is_some() {
            run.reminder.sent(last_message.take());
        }
    }
    (news.is_some() || !inbox.held.is_empty()).then(|| inbox.take_with(news))
}

enum Sleep {
    /// What to tell it; human messages are in the inbox. `None` and no message: finished.
    News(Option<String>),
    /// It sleeps for so long that its process can stop.
    Long,
}

/// Until the agents it created have all finished, or somebody writes to it.
async fn nap(ctx: &ExecutionCtx, run: &AgentRun, inbox: &mut Inbox) {
    while !run.team.running().is_empty() && inbox.held.is_empty() && !ctx.has_mail(&run.id) {
        tokio::select! {
            Some(message) = inbox.rx.recv() => inbox.held.push(message),
            () = run.team.wake.notified() => {}
        }
    }
    ctx.wait_resumed().await;
}

/// The turn is over. An agent is finished when its whole branch is: while agents it created
/// still work, it sleeps (its slot goes to another agent). `can_stop`: its session can be
/// resumed, so its process need not wait with it.
async fn sleep_until_news(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    inbox: &mut Inbox,
    can_stop: bool,
) -> Sleep {
    if run.team.is_completed() {
        return Sleep::News(None);
    }
    if !run.team.running().is_empty() {
        ctx.set_agent_status(&run.id, AgentStatus::Asleep);
        let limit = ctx
            .services
            .scheduler
            .inspect(|s| s.limits().long_wait_after)
            .filter(|_| can_stop);
        let long = async {
            match limit {
                Some(limit) => tokio::time::sleep(limit).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = run.slot.wait(WaitReason::SubAgents, nap(ctx, run, inbox)) => {}
            () = long => return Sleep::Long,
        }
        ctx.set_agent_status(&run.id, AgentStatus::Running);
        inbox.pull();
        return Sleep::News(ctx.wake_prompt(&run.id, &run.team));
    }
    // Results it never asked for; a message it never read does not hold it back.
    Sleep::News(
        run.team
            .has_untold()
            .then(|| ctx.wake_prompt(&run.id, &run.team))
            .flatten(),
    )
}

/// What the agent forgot, if anything.
async fn reminder_of(ctx: &Arc<ExecutionCtx>, run: &AgentRun) -> Option<String> {
    let missing = ctx
        .with_agent(&run.id, |e| e.scope.clone())
        .map(|scope| {
            missing_outputs(&scope, &run.outputs)
                .into_iter()
                .filter(|output| bare_output(&scope, output).is_none())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let step_open = run.role == Role::Supervisor && !run.team.is_completed();
    let loose = super::worktrees::loose_ends(ctx, &run.id).await;
    ctx.reminder(&run.id, &missing, loose, step_open)
}

fn log_tool_error(run: &AgentRun, tool: &str, error: &ToolError) {
    tracing::warn!(agent = %run.id, tool, error = %error, "tool call failed");
}

/// The prompt of an agent: the task, its inputs and the outputs it must write.
fn build_prompt(
    ctx: &ExecutionCtx,
    scope: &Scope,
    inputs: &[String],
    outputs: &[String],
    extra: Option<&str>,
) -> String {
    let task = &ctx.task;
    let mut out = format!("# Task: {}\n\n", task.title);
    if !task.description.trim().is_empty() {
        out.push_str(task.description.trim_end());
        out.push_str("\n\n");
    }
    if !task.success_criteria.is_empty() {
        out.push_str("## Success criteria\n\n");
        for c in &task.success_criteria {
            out.push_str(&format!("- {c}\n"));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "Task statement: {}\n\n",
        scope.artifacts.path(TASK_MD).display()
    ));
    let images = scope
        .artifacts
        .root_dir()
        .join(crate::artifacts::TASK_ATTACHMENTS_DIR);
    if images.is_dir() {
        out.push_str(&format!(
            "Images referenced in the description are files in {}\n\n",
            images.display()
        ));
    }
    if !inputs.is_empty() {
        out.push_str("## Inputs\n\n");
        for name in inputs {
            if scope.artifacts.exists(name) {
                out.push_str(&format!(
                    "- {name}: {}\n",
                    scope.artifacts.path(name).display()
                ));
            } else {
                out.push_str(&format!("- {name}: (not available)\n"));
            }
        }
        out.push('\n');
    }
    if inputs.iter().any(|i| i == HUMAN_FEEDBACK_MD) && scope.artifacts.exists(HUMAN_FEEDBACK_MD) {
        out.push_str(
            "A human reviewed the previous attempt: address the feedback in human_feedback.md.\n\n",
        );
    }
    if !outputs.is_empty() {
        out.push_str(
            "## Outputs\n\nWrite each of these artifacts with the `write_artifact` tool. \
             Pass the name exactly as written here, extension included:\n\n",
        );
        for name in outputs {
            out.push_str(&format!("- `{name}`\n"));
        }
        out.push('\n');
    }
    out.push_str(&ctx.documents_prompt());
    if let Some(extra) = extra {
        out.push_str(extra.trim_end());
        out.push('\n');
    }
    out
}

/// The artifact an agent wrote instead of `output`, without its extension.
fn bare_output<'a>(scope: &Scope, output: &'a str) -> Option<&'a str> {
    let (stem, _ext) = output.rsplit_once('.')?;
    (!stem.is_empty() && !scope.artifacts.exists(output) && scope.artifacts.exists(stem))
        .then_some(stem)
}

/// Agents sometimes drop the extension (`result` for `result.md`). When an expected output
/// is missing but an artifact with its bare stem exists, copy it under the expected name
/// (journaled as a normal write) so the step does not fail on a naming slip.
fn adopt_bare_outputs(
    ctx: &ExecutionCtx,
    scope: &Scope,
    step: &StepId,
    agent: &AgentId,
    outputs: &[String],
) -> Result<(), EngineError> {
    for output in outputs {
        let Some(stem) = bare_output(scope, output) else {
            continue;
        };
        let bytes = std::fs::read(scope.artifacts.path(stem)).map_err(|e| {
            EngineError::Invalid(format!(
                "cannot read artifact {stem} to adopt it as {output}: {e}"
            ))
        })?;
        tracing::debug!(
            stem,
            output,
            "adopting an artifact written without its extension"
        );
        ctx.put_artifact(scope, step, output, &bytes)?;
        ctx.publish_artifact(agent, scope, output, &bytes);
    }
    Ok(())
}

fn missing_outputs(scope: &Scope, outputs: &[String]) -> Vec<String> {
    outputs
        .iter()
        .filter(|o| !scope.artifacts.exists(o))
        .cloned()
        .collect()
}

/// Why agents are stopped with the one that created them.
const PARENT_ENDED: &str = "stopped: the agent that created it is over";

// ---------------------------------------------------------------------------
// agent step
// ---------------------------------------------------------------------------

pub(crate) async fn agent_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedAgentStep,
    id: &StepId,
) -> StepResult {
    let mut inputs: Vec<String> = step.input.iter().map(str::to_owned).collect();
    if ctx.take_feedback_target(id)
        && scope.artifacts.exists(HUMAN_FEEDBACK_MD)
        && !inputs.iter().any(|i| i == HUMAN_FEEDBACK_MD)
    {
        inputs.push(HUMAN_FEEDBACK_MD.to_owned());
    }
    let outputs: Vec<String> = step.output.iter().map(str::to_owned).collect();
    ctx.materialize(scope, inputs.iter().map(String::as_str))?;
    let prompt = build_prompt(ctx, scope, &inputs, &outputs, None);
    let crew = Arc::new(Crew {
        allowed: ctx.resolved.agents.clone(),
        recipe: false,
        max_agents: scope.max_agents,
    });
    let interrupted = ctx.take_restart(id);
    let Registered {
        id: agent_id,
        slot,
        team,
        workdir,
    } = ctx.register_agent(NewAgent {
        name: &step.agent.name,
        step: id,
        role: Role::StepAgent,
        scope,
        place: ctx.run_place(),
        repo: step.workdir.clone(),
        parent: None,
        label: None,
        depth: 0,
        crew: Arc::clone(&crew),
        bounded_by: None,
        key: None,
        prompt: None,
        saved: interrupted.as_ref().map(|i| &i.root),
    })?;
    let mut run = AgentRun {
        workdir,
        id: agent_id.clone(),
        slot,
        team,
        agent: step.agent.clone(),
        step: id.clone(),
        role: Role::StepAgent,
        prompt,
        outputs: outputs.clone(),
        reminder: Reminder::default(),
        restart: None,
        heard: AtomicBool::new(false),
    };
    if let Some(interrupted) = &interrupted {
        restart::go_on(ctx, scope, &mut run, &crew, interrupted);
    }
    let outcome = run_with_fallback(ctx, &mut run, Some(id)).await;
    ctx.stop_descendants(&agent_id, PARENT_ENDED).await;
    ctx.release_all_claims(&agent_id);
    let result = match outcome? {
        AgentOutcome::Completed(_) => {
            adopt_bare_outputs(ctx, scope, id, &agent_id, &outputs)?;
            let missing = missing_outputs(scope, &outputs);
            if missing.is_empty() {
                Ok(StepOutcome::Done)
            } else {
                Err(StepFail::Failed(format!(
                    "agent {} did not write: {}",
                    run.agent.name,
                    missing.join(", ")
                )))
            }
        }
        AgentOutcome::Failed(reason) => Err(StepFail::Failed(reason)),
    };
    let status = if result.is_ok() {
        AgentStatus::Succeeded
    } else {
        AgentStatus::Failed
    };
    ctx.set_agent_status(&agent_id, status);
    result
}

// ---------------------------------------------------------------------------
// supervised step
// ---------------------------------------------------------------------------

fn supervisor_instructions(step: &ResolvedSupervisedStep, max_agents: Option<u32>) -> String {
    let mut out = String::from(
        "## Supervision\n\nYou coordinate sub-agents. Start them with `spawn_agent`, then wait \
         for them with `wait_agent` or end your turn: you are woken up with their results. \
         Call `complete_step` once their work is done (it is refused while a sub-agent runs).\n\nAllowed agents:\n\n",
    );
    for agent in &step.allowed_agents {
        out.push_str(&format!("- {}\n", agent.name));
    }
    if let Some(max) = max_agents {
        out.push_str(&format!("\nAt most {max} sub-agent(s) at a time.\n"));
    }
    out
}

pub(crate) async fn supervised_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedSupervisedStep,
    id: &StepId,
) -> StepResult {
    let inputs: Vec<String> = step.input.iter().map(str::to_owned).collect();
    let outputs: Vec<String> = step.output.iter().map(str::to_owned).collect();
    ctx.materialize(scope, inputs.iter().map(String::as_str))?;
    let mut instructions =
        supervisor_instructions(step, min_limit(step.max_agents, scope.max_agents));
    let interrupted = ctx.take_restart(id);
    if interrupted.is_none()
        && let Some(notice) = restart::runs_note(ctx.task.started_runs.iter())
    {
        instructions.push('\n');
        instructions.push_str(notice.trim_end());
        instructions.push('\n');
    }
    let prompt = build_prompt(ctx, scope, &inputs, &outputs, Some(&instructions));
    let crew = Arc::new(Crew {
        allowed: step.allowed_agents.clone(),
        recipe: true,
        max_agents: min_limit(step.max_agents, scope.max_agents),
    });
    let Registered {
        id: agent_id,
        slot,
        team,
        workdir,
    } = ctx.register_agent(NewAgent {
        name: &step.supervisor.name,
        step: id,
        role: Role::Supervisor,
        scope,
        place: ctx.run_place(),
        repo: None,
        parent: None,
        label: None,
        depth: 0,
        crew: Arc::clone(&crew),
        bounded_by: None,
        key: None,
        prompt: None,
        saved: interrupted.as_ref().map(|i| &i.root),
    })?;
    let mut run = AgentRun {
        workdir,
        id: agent_id.clone(),
        slot,
        team: Arc::clone(&team),
        agent: step.supervisor.clone(),
        step: id.clone(),
        role: Role::Supervisor,
        prompt,
        outputs: outputs.clone(),
        reminder: Reminder::default(),
        restart: None,
        heard: AtomicBool::new(false),
    };
    if let Some(interrupted) = &interrupted {
        restart::go_on(ctx, scope, &mut run, &crew, interrupted);
    }
    let outcome = run_with_fallback(ctx, &mut run, Some(id)).await;
    ctx.stop_descendants(&agent_id, PARENT_ENDED).await;
    ctx.release_all_claims(&agent_id);
    let result = match outcome? {
        AgentOutcome::Completed(_) if !team.is_completed() => Err(StepFail::Failed(format!(
            "supervisor {} ended without calling complete_step",
            run.agent.name
        ))),
        AgentOutcome::Completed(_) => {
            adopt_bare_outputs(ctx, scope, id, &agent_id, &outputs)?;
            let missing = missing_outputs(scope, &outputs);
            if missing.is_empty() {
                Ok(StepOutcome::Done)
            } else {
                Err(StepFail::Failed(format!(
                    "supervised step did not produce: {}",
                    missing.join(", ")
                )))
            }
        }
        AgentOutcome::Failed(reason) => Err(StepFail::Failed(reason)),
    };
    let status = if result.is_ok() {
        AgentStatus::Succeeded
    } else {
        AgentStatus::Failed
    };
    ctx.set_agent_status(&agent_id, status);
    result
}

/// Runs an agent created by another agent (see `team::spawn`) on its own task.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_sub_agent(
    ctx: Arc<ExecutionCtx>,
    registered: Registered,
    agent: ResolvedAgent,
    scope: &Scope,
    step: StepId,
    prompt: &str,
    ending: Arc<Ending>,
    parent: Arc<Team>,
    restart: Option<Restart>,
) -> AbortHandle {
    let mut run = AgentRun {
        workdir: registered.workdir,
        id: registered.id,
        slot: registered.slot,
        team: registered.team,
        agent,
        step,
        role: Role::SubAgent,
        prompt: build_prompt(&ctx, scope, &[], &[], Some(prompt)),
        outputs: Vec::new(),
        reminder: Reminder::default(),
        restart,
        heard: AtomicBool::new(false),
    };
    tokio::spawn(async move {
        let outcome = run_with_fallback(&ctx, &mut run, None).await;
        if !ending.claim() {
            return; // Stopped meanwhile: who stopped it says so.
        }
        // Claimed first: nobody can cut this clean-up short.
        ctx.stop_descendants(&run.id, PARENT_ENDED).await;
        ctx.release_all_claims(&run.id);
        let (message, error) = match outcome {
            Ok(AgentOutcome::Completed(message)) => (message, None),
            Ok(AgentOutcome::Failed(error)) => (None, Some(error)),
            Err(e) => (None, Some(e.to_string())),
        };
        let succeeded = error.is_none();
        let status = if succeeded {
            AgentStatus::Succeeded
        } else {
            AgentStatus::Failed
        };
        ctx.set_agent_status(&run.id, status);
        ending.publish(SubAgentResult {
            agent: run.id.clone(),
            name: run.agent.name.clone(),
            succeeded,
            message,
            error,
        });
        parent.wake.notify_one();
    })
    .abort_handle()
}
