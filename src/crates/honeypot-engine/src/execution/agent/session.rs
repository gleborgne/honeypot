//! The sessions of one attempt: start, stop, sleep, park and resume.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use honeypot_core::ExecutionEvent;
use honeypot_harness::{MidTurn, SessionSpec, UserMessage};
use tokio::sync::mpsc;

use crate::error::EngineError;
use crate::messages::{InboxMessage, LiveSession};
use crate::scheduler::{AgentRequest, QuotaKey};
use crate::tools::AgentStatus;

use crate::execution::ctx::ExecutionCtx;
use crate::execution::restart::Restart;
use crate::execution::team::Grant;
use crate::execution::{ENV_AGENT, ENV_AGENT_ID, ENV_EXECUTION, ENV_ROLE, ENV_STEP};

use super::idle::{nap, next_turn};
use super::opening::{Inbox, Next, Opening, after_restart, resume_prompt};
use super::setup::{mcp_session, remove_session_dir, session_dir, skill_sources};
use super::turn::{Turn, play_turn};
use super::{AgentRun, Attempt, effort_name, role_name};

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

pub(super) async fn attempt(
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
