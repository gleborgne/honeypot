//! The sessions of one attempt: start, stop, sleep, park and resume.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use honeypot_core::{ExecutionEvent, HarnessKind, HumanAnswer};
use honeypot_harness::{Harness, LiveSettings, MidTurn, SessionSpec};

use crate::error::EngineError;
use crate::mailbox::Mailbox;
use crate::messages::LiveSession;
use crate::scheduler::{AgentRequest, QuotaKey};
use crate::tools::AgentStatus;
use crate::turns::Outgoing;

use crate::execution::ctx::{ExecutionCtx, ParkedRequest};
use crate::execution::restart::Restart;
use crate::execution::team::Grant;
use crate::execution::{ENV_AGENT, ENV_AGENT_ID, ENV_EXECUTION, ENV_ROLE, ENV_STEP};

use super::idle::{called, nap, next_turn};
use super::opening::{Next, Opening, after_restart, resume_prompt};
use super::setup::{mcp_session, remove_session_dir, session_dir, skill_sources};
use super::turn::{Turn, play_turn};
use super::{AgentRun, Attempt, effort_name, role_name};

/// While no process runs, human messages wait for the next session.
pub(super) fn hold_messages(ctx: &ExecutionCtx, run: &AgentRun) {
    ctx.with_agent(&run.id, |e| {
        e.live.get_or_insert(LiveSession {
            mid_turn: MidTurn::Queue,
            accepts_images: true,
        });
    });
}

pub(super) async fn attempt(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    inbox: &Mailbox,
    restart: Option<Restart>,
) -> Result<Attempt, EngineError> {
    let first = match restart {
        Some(restart) => after_restart(run, restart, inbox),
        None => Next::Open(Opening {
            resume: None,
            outgoing: Outgoing::text(run.prompt.clone()).with(inbox.take_next()),
            last_message: None,
        }),
    };
    let result = play_sessions(ctx, run, first, inbox).await;
    ctx.with_agent(&run.id, |e| e.live = None);
    result.map(|attempt| run.reminder.settle(attempt))
}

/// Waits without a process for what the next session starts with. `Err`: the agent is over.
async fn opening_of(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    inbox: &Mailbox,
    next: Next,
) -> Result<Opening, Attempt> {
    match next {
        Next::Open(opening) => Ok(opening),
        Next::Doze {
            session,
            note,
            mut last_message,
        } => {
            hold_messages(ctx, run);
            nap(ctx, run, inbox).await;
            let news = ctx.wake_prompt(&run.id, &run.team);
            match next_turn(ctx, run, inbox, news, &mut last_message).await {
                None => Err(Attempt::Completed(last_message)),
                Some(outgoing) => Ok(Opening {
                    resume: Some(session),
                    outgoing: outgoing.after(note.map(Outgoing::text)),
                    last_message,
                }),
            }
        }
        Next::Wait {
            session,
            carry,
            last_message,
        } => {
            hold_messages(ctx, run);
            ctx.set_agent_status(&run.id, AgentStatus::WaitingMessage);
            let mut humans = Vec::new();
            while humans.is_empty() {
                called(ctx, inbox).await;
                humans = inbox.take_call();
            }
            Ok(Opening {
                resume: session,
                outgoing: Outgoing::humans(humans).after(carry),
                last_message,
            })
        }
    }
}

/// Everything a session is started with.
fn spec_of(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    settings: &LiveSettings,
    resume: Option<String>,
    mcp_config: Option<serde_json::Value>,
    mut env: BTreeMap<String, String>,
) -> SessionSpec {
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
    SessionSpec {
        workdir: run.workdir.clone(),
        additional_dirs,
        command: run.agent.command.clone(),
        model: settings.model.clone(),
        effort: settings.effort.clone(),
        system_prompt: run.agent.instructions.clone(),
        mcp_config,
        resume,
        env,
        user_settings: run.agent.user_settings,
        session_dir: Some(session_dir(ctx, run)),
        skills: skill_sources(&run.agent),
        mcp_servers: run.agent.mcp_servers.clone(),
        tools: run.agent.tools.clone(),
    }
}

/// Starts one session and plays its turns.
async fn play_session(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    harness: &dyn Harness,
    bridged: bool,
    opening: Opening,
) -> Result<Turn, EngineError> {
    let mut env = BTreeMap::from([
        (ENV_EXECUTION.to_owned(), ctx.id.to_string()),
        (ENV_AGENT_ID.to_owned(), run.id.to_string()),
        (ENV_AGENT.to_owned(), run.agent.name.clone()),
        (ENV_STEP.to_owned(), run.step.to_string()),
        (ENV_ROLE.to_owned(), role_name(run.role).to_owned()),
    ]);
    // Revoked when this session is over: its token no longer opens the MCP server.
    let (mcp_config, _token) = mcp_session(ctx, run, bridged, &mut env);
    let settings = ctx.wanted_settings(&run.id);
    let resume = opening.resume.clone();
    let spec = spec_of(ctx, run, &settings, resume, mcp_config, env);
    let mut session = match harness.start(spec).await {
        Ok(session) => session,
        Err(e) => {
            // It took nothing: another session may.
            ctx.inbox_of(&run.id).put_back(opening.outgoing.humans);
            return Ok(Turn::End(Attempt::Failed(format!(
                "cannot start the session: {e}"
            ))));
        }
    };
    ctx.with_agent(&run.id, |e| {
        e.live = Some(LiveSession {
            mid_turn: session.mid_turn(),
            accepts_images: session.accepts_images(),
        });
        e.context.start(run.agent.harness, settings.model.clone());
    });
    let result = match ctx.append(ExecutionEvent::AgentSessionStarted {
        step: run.step.clone(),
        agent: run.id.to_string(),
        name: run.agent.name.clone(),
        harness: run.agent.harness,
        model: settings.model.clone(),
    }) {
        Ok(()) => play_turn(ctx, run, session.as_mut(), bridged, opening, settings).await,
        Err(e) => Err(e),
    };
    if matches!(result, Ok(Turn::End(_)) | Err(_)) {
        // Over: a message written from now on is refused.
        ctx.with_agent(&run.id, |e| e.live = None);
    }
    if let Err(e) = session.stop().await {
        tracing::debug!(agent = %run.id, error = %e, "stopping the session");
    }
    result
}

pub(super) async fn play_sessions(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    first: Next,
    inbox: &Mailbox,
) -> Result<Attempt, EngineError> {
    let kind = run.agent.harness;
    let Some(harness) = ctx.services.harnesses.get(kind) else {
        return Ok(Attempt::Failed(format!("no harness registered for {kind}")));
    };
    let bridged = ctx.services.harnesses.bridges_tools(kind);
    ctx.with_agent(&run.id, |e| {
        e.permissions = run.agent.permissions.clone();
        e.grant = Some(Grant::of(&run.agent));
        e.controls = harness.controls();
        e.defaults = LiveSettings {
            model: run.agent.model.clone(),
            effort: effort_name(&run.agent),
        };
    });
    // It may wait a long time for a free slot: what the human writes meanwhile is kept.
    hold_messages(ctx, run);
    let mut next = first;
    loop {
        let mut opening = match opening_of(ctx, run, inbox, next).await {
            Ok(opening) => opening,
            Err(attempt) => return Ok(attempt),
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
        // Written while it waited for its slot.
        opening.outgoing = opening.outgoing.with(inbox.take_call());

        // Taken before the start: a sign-in that comes after it counts.
        let sign_ins = ctx.services.sign_in.count(kind);
        let result = play_session(ctx, run, harness.as_ref(), bridged, opening).await;
        inbox.end_turn();
        // What the connector placed for the session (skills…) goes away. A resumed session
        // gets a fresh copy.
        remove_session_dir(&session_dir(ctx, run));
        run.slot.release().await;
        next = match result? {
            Turn::End(attempt) => return Ok(attempt),
            Turn::Asleep {
                session,
                last_message,
            } => {
                tracing::info!(agent = %run.id, "process stopped until its agents have finished");
                Next::Doze {
                    session,
                    note: None,
                    last_message,
                }
            }
            Turn::Stopped {
                session,
                carry,
                last_message,
            } => Next::Wait {
                session,
                carry,
                last_message,
            },
            Turn::Reopen {
                session,
                next,
                last_message,
            } => Next::Open(Opening {
                resume: Some(session),
                outgoing: next,
                last_message,
            }),
            Turn::SignedOut {
                session,
                unanswered,
                last_message,
            } => {
                let outgoing = signed_out(ctx, run, inbox, kind, sign_ins, unanswered).await?;
                Next::Open(Opening {
                    resume: session,
                    outgoing,
                    last_message,
                })
            }
            Turn::Parked {
                session,
                parked,
                previous,
                last_message,
            } => {
                // The process is stopped: its pending calls are gone with it.
                drop(previous);
                tracing::info!(agent = %run.id, "agent parked until the human answers");
                match answers_of(parked).await {
                    Ok(answers) => Next::Open(Opening {
                        resume: Some(session),
                        outgoing: Outgoing::text(resume_prompt(&answers)).with(inbox.take_next()),
                        last_message,
                    }),
                    Err(reason) => return Ok(Attempt::Failed(reason)),
                }
            }
        };
    }
}

/// Waits for the sign-in, then gives what the agent left without an answer, and what the
/// human wrote meanwhile.
async fn signed_out(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    inbox: &Mailbox,
    kind: HarnessKind,
    sign_ins: u64,
    unanswered: Outgoing,
) -> Result<Outgoing, EngineError> {
    ctx.append(ExecutionEvent::AgentSignedOut {
        step: run.step.clone(),
        agent: run.id.to_string(),
        text: unanswered.message().text,
        attachments: unanswered.all_attachments(),
    })?;
    ctx.set_agent_status(&run.id, AgentStatus::WaitingSignIn);
    tracing::info!(agent = %run.id, %kind, "agent parked until the human signs in");
    ctx.services.sign_in.wait(kind, sign_ins).await;
    Ok(unanswered.with(inbox.take_call()))
}

/// The questions of a parked agent with their answers, once all are there.
async fn answers_of(parked: Vec<ParkedRequest>) -> Result<Vec<(String, HumanAnswer)>, String> {
    let mut answers = Vec::new();
    for p in parked {
        match p.answer.await {
            Ok(answer) => answers.push((p.prompt, answer)),
            Err(_) => {
                return Err(format!(
                    "request {} was dropped while the agent was parked",
                    p.request
                ));
            }
        }
    }
    Ok(answers)
}
