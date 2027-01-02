//! The sessions of one attempt: start, stop, sleep, park and resume.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use honeypot_core::{Actor, AgentOutOfCredit, ExecutionEvent, HumanAnswer, MessageDelivery};
use honeypot_harness::{Harness, LiveSettings, MidTurn, SessionSpec};
use honeypot_trace::{Cause, SessionStart};

use crate::accounts::Working;
use crate::error::EngineError;
use crate::handover;
use crate::mailbox::Mailbox;
use crate::messages::LiveSession;
use crate::scheduler::{AgentRequest, Permit, WaitReason};
use crate::sync::lock;
use crate::tools::AgentStatus;
use crate::turns::Outgoing;

use crate::execution::ctx::{ExecutionCtx, ParkedRequest};
use crate::execution::launch::journal_events;
use crate::execution::restart::Restart;
use crate::execution::team::Grant;
use crate::execution::{ENV_AGENT, ENV_AGENT_ID, ENV_EXECUTION, ENV_ROLE, ENV_STEP};

use super::idle::{called, nap, next_turn};
use super::opening::{Next, Opening, after_restart, resume_prompt};
use super::setup::{mcp_session, remove_session_dir, session_dir, skill_sources};
use super::turn::{Turn, play_turn};
use super::{AgentRun, Attempt, Exhausted, effort_name, role_name, suggestion, traced};

/// While no process runs, human messages wait for the next session.
pub(super) fn hold_messages(ctx: &ExecutionCtx, run: &AgentRun) {
    ctx.with_agent(&run.id, |e| {
        e.live.get_or_insert(LiveSession {
            mid_turn: MidTurn::Queue,
            accepts_images: true,
        });
    });
}

/// Where an attempt starts from.
pub(super) enum Start {
    /// The beginning of the work.
    Fresh,
    /// Where the service left it when it stopped.
    Again(Restart),
    /// Where its account ran out of credit.
    GoOn(Opening),
}

pub(super) async fn attempt(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    inbox: &Mailbox,
    start: Start,
) -> Result<Attempt, EngineError> {
    run.trace.because(match start {
        Start::Fresh => Cause::Start,
        Start::Again(_) => Cause::Restart,
        Start::GoOn(_) => Cause::Account,
    });
    let first = match start {
        Start::Again(restart) => after_restart(run, restart, inbox),
        Start::GoOn(opening) => Next::Open(opening),
        Start::Fresh => Next::Open(Opening {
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
        Next::Asked {
            session,
            note,
            questions,
        } => {
            hold_messages(ctx, run);
            ctx.set_agent_status(&run.id, AgentStatus::Running);
            let waiting = questions
                .into_iter()
                .map(|asked| ctx.reopen_question(&run.step, &run.id, asked))
                .collect();
            let answers = run
                .slot
                .wait(WaitReason::Human, ctx.then_held(answers_of(waiting)))
                .await
                .map_err(Attempt::Failed)?;
            run.trace.answered(&answers);
            Ok(Opening {
                resume: Some(session),
                outgoing: Outgoing::text(format!("{note}\n{}", resume_prompt(&answers)))
                    .with(inbox.take_next()),
                last_message: None,
            })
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
    other_account: bool,
    mcp_config: Option<serde_json::Value>,
    mut env: BTreeMap<String, String>,
) -> SessionSpec {
    // The agent's own git commands need `core.longpaths` on Windows too.
    crate::git_env::add_platform_git_config(&mut env);
    // The other repositories, then what it only reads (writing there is denied by the
    // policy): the artifacts folder, so it reads its inputs (`task.md`, `plan.md`…)
    // without a permission prompt, and the repositories outside its worktree.
    let (write, read) = ctx.dirs_of(&run.id).unwrap_or_default();
    if !ctx.resolved.read_only
        && let Err(e) = std::fs::create_dir_all(ctx.folder.run_drafts(&ctx.id))
    {
        tracing::warn!(agent = %run.id, error = %e, "creating the folder of the drafts");
    }
    let additional_dirs: Vec<PathBuf> = write
        .into_iter()
        .filter(|d| *d != run.workdir)
        .chain(read)
        .filter(|d| d.is_dir())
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
        other_account,
        env,
        user_settings: run.agent.user_settings,
        session_dir: Some(session_dir(ctx, run)),
        skills: skill_sources(&run.agent),
        mcp_servers: run.agent.mcp_servers.clone(),
        tools: run.agent.tools.clone(),
        read_only: ctx.resolved.read_only,
        codex_full_access: super::manages_codex_access(&run.agent, ctx.resolved.read_only)
            .then(|| ctx.codex_full_access(&run.id)),
        suggests: suggestion::is_wanted(ctx, run),
    }
}

/// The account of the run, and a slot under it. Nothing new starts while the human holds the
/// execution (a slot granted meanwhile goes back).
async fn slot_for(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
) -> Result<(Working, Permit), EngineError> {
    let services = &ctx.services;
    loop {
        ctx.wait_resumed().await;
        let account = ctx.account(run.agent.harness);
        ctx.settle_account(&account)?;
        if services.quota.is_paused(&account.key) && ctx.leave_account(&account.key)? {
            continue;
        }
        let request = AgentRequest::new(ctx.project.clone(), account.key.clone())
            .with_execution(ctx.id.clone())
            .with_task(ctx.task.id.clone())
            .with_step(run.step.clone());
        let permit = tokio::select! {
            biased;
            permit = services.scheduler.acquire(request) => permit,
            () = ctx.account_left(&account.key) => continue,
        };
        if !ctx.is_held() {
            return Ok((account, permit));
        }
    }
}

/// The opening of a new session, for an agent whose conversation could not follow it to
/// another account.
fn handed_over(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    opening: Opening,
) -> Result<Opening, EngineError> {
    let events = journal_events(&ctx.folder.run_events(&ctx.id))?;
    let told: Vec<String> = opening
        .outgoing
        .humans
        .iter()
        .map(|m| m.id.clone())
        .collect();
    let note = handover::note(&events, run.id.as_str(), &told);
    Ok(Opening {
        resume: None,
        outgoing: handover::hand_over(note, Some(&run.prompt), opening.outgoing),
        last_message: opening.last_message,
    })
}

/// Brings the conversation to `account` when it is kept under another one, then plays it. One
/// that cannot follow is told to a new session.
async fn play_under(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    harness: &dyn Harness,
    bridged: bool,
    opening: Opening,
    account: &Working,
) -> Result<Turn, EngineError> {
    let from = lock(&run.trace.account).replace(account.key.clone());
    let from = from.filter(|from| *from != account.key);
    let (Some(session), Some(from)) = (&opening.resume, from) else {
        return play_session(ctx, run, harness, bridged, opening, account, false).await;
    };
    let mut spare = opening.clone();
    if ctx.services.carry(session, &from, &account.key).await {
        let heard = run.heard.swap(false, Ordering::SeqCst);
        let result = play_session(ctx, run, harness, bridged, opening, account, false).await;
        let taken = run.heard.fetch_or(heard, Ordering::SeqCst);
        match result {
            Ok(Turn::End(Attempt::Failed(reason))) if !taken => {
                tracing::warn!(agent = %run.id, reason, "the conversation did not follow");
            }
            result => return result,
        }
        // It took nothing: they are back in the mailbox.
        spare.outgoing.humans = ctx.inbox_of(&run.id).take_next();
        hold_messages(ctx, run);
    }
    let opening = handed_over(ctx, run, spare)?;
    play_session(ctx, run, harness, bridged, opening, account, true).await
}

/// The words the human opened the conversation with: its first message, once. The agent has them
/// in its prompt.
fn open_words(ctx: &ExecutionCtx, run: &AgentRun) -> Result<(), EngineError> {
    let Some(words) = &ctx.task.said else {
        return Ok(());
    };
    if ctx.words_said.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    ctx.append(ExecutionEvent::HumanMessage {
        step: run.step.clone(),
        agent: run.id.to_string(),
        id: crate::messages::new_message_id(),
        text: words.clone(),
        attachments: Vec::new(),
        delivery: MessageDelivery::Immediate,
        by: Actor::Human,
    })
}

/// Starts one session and plays its turns. `handover`: it takes over from one whose
/// conversation is lost.
async fn play_session(
    ctx: &Arc<ExecutionCtx>,
    run: &AgentRun,
    harness: &dyn Harness,
    bridged: bool,
    opening: Opening,
    account: &Working,
    handover: bool,
) -> Result<Turn, EngineError> {
    let mut env = BTreeMap::from([
        (ENV_EXECUTION.to_owned(), ctx.id.to_string()),
        (ENV_AGENT_ID.to_owned(), run.id.to_string()),
        (ENV_AGENT.to_owned(), run.agent.name.clone()),
        (ENV_STEP.to_owned(), run.step.to_string()),
        (ENV_ROLE.to_owned(), role_name(run.role).to_owned()),
    ]);
    env.extend(account.env.clone());
    // Revoked when this session is over: its token no longer opens the MCP server.
    let (mcp_config, _token) = mcp_session(ctx, run, bridged, &mut env);
    let settings = ctx.wanted_settings(&run.id);
    let resume = opening.resume.clone();
    let moved = account.switched && resume.is_some();
    let spec = spec_of(ctx, run, &settings, resume, moved, mcp_config, env);
    let start = traced::session(ctx, run, &spec, handover);
    let began = Instant::now();
    let mut session = match harness.start(spec).await {
        Ok(session) => session,
        Err(e) => {
            if let Some(start) = start {
                let start = SessionStart {
                    failed: true,
                    ..start
                };
                traced::started(ctx, run, start, began.elapsed());
            }
            // It took nothing: another session may.
            ctx.inbox_of(&run.id).put_back(opening.outgoing.humans);
            return Ok(Turn::End(Attempt::Failed(format!(
                "cannot start the session: {e}"
            ))));
        }
    };
    if let Some(start) = start {
        traced::started(ctx, run, start, began.elapsed());
    }
    ctx.with_agent(&run.id, |e| {
        e.live = Some(LiveSession {
            mid_turn: session.mid_turn(),
            accepts_images: session.accepts_images(),
        });
        e.context.start(run.agent.harness, settings.model.clone());
    });
    let result = match ctx
        .append(ExecutionEvent::AgentSessionStarted {
            step: run.step.clone(),
            agent: run.id.to_string(),
            name: run.agent.name.clone(),
            harness: run.agent.harness,
            model: settings.model.clone(),
            account: account.named.clone(),
            handover,
        })
        .and_then(|()| open_words(ctx, run))
    {
        Ok(()) => {
            let session = session.as_mut();
            play_turn(ctx, run, session, bridged, opening, settings, &account.key).await
        }
        Err(e) => Err(e),
    };
    if matches!(result, Ok(Turn::End(_)) | Err(_)) {
        // Over: a message written from now on is refused.
        ctx.with_agent(&run.id, |e| e.live = None);
    }
    if matches!(result, Ok(Turn::End(Attempt::Completed(_)))) && suggestion::is_wanted(ctx, run) {
        suggestion::wait_then_stop(ctx, run, session);
    } else if let Err(e) = session.stop().await {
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
        e.controls = super::controls(harness.controls(), &run.agent, ctx.resolved.read_only);
        e.harness = Some(kind);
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
        let queued = Instant::now();
        let (account, permit) = slot_for(ctx, run).await?;
        if ctx.services.tracer.is_on() {
            *lock(&run.trace.queued) = queued.elapsed();
        }
        run.slot.set(permit).await;
        ctx.set_agent_status(&run.id, AgentStatus::Running);
        // Written while it waited for its slot.
        opening.outgoing = opening.outgoing.with(inbox.take_call());

        // Taken before the start: a sign-in that comes after it counts.
        let sign_ins = ctx.services.sign_in.count(&account.key);
        let result = play_under(ctx, run, harness.as_ref(), bridged, opening, &account).await;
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
                if ctx.resolved.read_only {
                    ctx.append(ExecutionEvent::AgentSignedOut {
                        step: run.step.clone(),
                        agent: run.id.to_string(),
                        text: String::new(),
                        attachments: Vec::new(),
                    })?;
                    return Ok(Attempt::Failed(format!("{kind} is signed out")));
                }
                let outgoing = signed_out(ctx, run, inbox, &account, sign_ins, unanswered).await?;
                run.trace.because(Cause::Account);
                Next::Open(Opening {
                    resume: session,
                    outgoing,
                    last_message,
                })
            }
            Turn::Exhausted {
                session,
                unanswered,
                humans,
                last_message,
            } => {
                let opening = Opening {
                    resume: session,
                    outgoing: unanswered,
                    last_message,
                };
                if !out_of_credit(ctx, run, &account, &opening.outgoing)? {
                    return Ok(Attempt::Quota(Box::new(Exhausted {
                        account,
                        opening,
                        humans,
                    })));
                }
                run.trace.because(Cause::Account);
                Next::Open(opening)
            }
            Turn::Parked {
                session,
                parked,
                previous,
                last_message,
            } => {
                // The process is stopped: its pending calls are gone with it.
                drop(previous);
                tracing::info!(agent = %run.id, "agent parked until the user answers");
                match answers_of(parked).await {
                    Ok(answers) => {
                        run.trace.answered(&answers);
                        Next::Open(Opening {
                            resume: Some(session),
                            outgoing: Outgoing::text(resume_prompt(&answers))
                                .with(inbox.take_next()),
                            last_message,
                        })
                    }
                    Err(reason) => return Ok(Attempt::Failed(reason)),
                }
            }
        };
    }
}

/// Nothing is left of `account`. Whether the run goes on under another one at once.
fn out_of_credit(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    account: &Working,
    unanswered: &Outgoing,
) -> Result<bool, EngineError> {
    ctx.append(ExecutionEvent::AgentOutOfCredit(AgentOutOfCredit {
        step: run.step.clone(),
        agent: run.id.to_string(),
        harness: account.key.harness,
        account: account.named.clone(),
        text: unanswered.message().text,
        attachments: unanswered.all_attachments(),
    }))?;
    ctx.services.quota.pause(account.key.clone());
    ctx.leave_account(&account.key)
}

/// Waits for the sign-in, or for another account, then gives what the agent left without an answer, and what the
/// human wrote meanwhile.
async fn signed_out(
    ctx: &ExecutionCtx,
    run: &AgentRun,
    inbox: &Mailbox,
    account: &Working,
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
    tracing::info!(agent = %run.id, account = %account.key, "agent parked until the user signs in");
    tokio::select! {
        () = ctx.services.sign_in.wait(&account.key, sign_ins) => {}
        () = ctx.account_left(&account.key) => {}
    }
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
