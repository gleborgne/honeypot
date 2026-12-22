//! One turn of a session: the events of the harness, until the turn ends.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use honeypot_core::{ExecutionEvent, HumanAnswer, PermissionDecision, Progress};
use honeypot_harness::{HarnessEvent, HarnessSession, MidTurn};
use tokio::sync::oneshot;

use crate::error::EngineError;
use crate::events::EngineEvent;
use crate::messages::{InboxMessage, journal_output};
use crate::scheduler::WaitReason;
use crate::tools::{ToolError, ToolRequest, engine_tool_name};

use crate::execution::ctx::{ExecutionCtx, ParkedRequest};

use super::idle::{Sleep, next_turn, sleep_until_news};
use super::opening::{Inbox, Opening};
use super::{AgentRun, Attempt};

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

pub(super) async fn play_turn(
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

fn log_tool_error(run: &AgentRun, tool: &str, error: &ToolError) {
    tracing::warn!(agent = %run.id, tool, error = %error, "tool call failed");
}
