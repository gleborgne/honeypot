//! One step: its `on_error` policy, and what the human does meanwhile.

use std::sync::Arc;

use honeypot_config::model::{ActionKind, OnError};
use honeypot_config::resolve::ResolvedStep;
use honeypot_core::{HumanAnswer, HumanRequestKind, StepId, StepState};
use honeypot_i18n::translate;

use crate::artifacts::HUMAN_FEEDBACK_MD;
use crate::error::EngineError;

use crate::execution::control::{Interrupt, InterruptKind, StepFrame};
use crate::execution::ctx::{ExecutionCtx, Scope};
use crate::execution::review::INVALID_ANSWER;

use super::{Flow, Halt, StepFail, StepOutcome, run_once};

fn on_error(step: &ResolvedStep) -> &OnError {
    match step {
        ResolvedStep::Agent(s) => &s.on_error,
        ResolvedStep::HumanGate(s) => &s.on_error,
        ResolvedStep::Supervised(s) => &s.on_error,
        ResolvedStep::Loop(s) => &s.on_error,
        ResolvedStep::Action(s) => &s.on_error,
        ResolvedStep::Orchestration(s) => &s.on_error,
    }
}

/// Steps that may change the code get a checkpoint first.
fn may_write(step: &ResolvedStep) -> bool {
    match step {
        ResolvedStep::HumanGate(_) => false,
        ResolvedStep::Action(a) => {
            matches!(a.action, ActionKind::RunCommand | ActionKind::RunChecks)
        }
        _ => true,
    }
}

/// What an interrupted step does next.
enum Settled {
    /// "Cancel this step": the step failed with this reason.
    Cancelled(String),
    /// "Go back before X": jump to X in this step list.
    Goto(String),
}

/// Cleans up after an interrupt of step `id` (see [`StepFrame`]).
async fn settle(ctx: &ExecutionCtx, id: &StepId, interrupt: Interrupt) -> Result<Settled, Halt> {
    match interrupt.kind {
        InterruptKind::CancelStep => {
            let reason = "cancelled by the user".to_owned();
            ctx.clean_interrupted(&interrupt.steps, &reason).await?;
            Ok(Settled::Cancelled(reason))
        }
        InterruptKind::Rewind { local, to, forced } => {
            let reason = format!("rewound to {to}");
            ctx.clean_interrupted(&interrupt.steps, &reason).await?;
            ctx.append(honeypot_core::ExecutionEvent::Rewound {
                to: to.clone(),
                forced,
            })?;
            if forced || !ctx.rollback_blocked() {
                ctx.restore_settled(&to).await?;
            } else {
                tracing::warn!(execution = %ctx.id, step = %to, "rewind without rollback: other executions share the branch");
            }
            ctx.set_step(id, StepState::Skipped, Some(reason))?;
            Ok(Settled::Goto(local))
        }
    }
}

/// Runs one step with its `on_error` policy. The human may pause before it starts,
/// cancel it, or go back to an earlier step of `siblings` (its own step list).
pub(super) async fn run_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedStep,
    siblings: &[ResolvedStep],
) -> Result<Flow, Halt> {
    let id = scope.step_id(step.id());
    let mut frame = StepFrame::enter(
        ctx,
        &id,
        siblings
            .iter()
            .map(|s| (s.id().to_owned(), scope.step_id(s.id())))
            .collect(),
    );
    // A step that goes on after a restart keeps the checkpoint it already has.
    let mut checkpoint = may_write(step) && !ctx.resolved.read_only && !ctx.restarts_in_place(&id);
    let mut retries = 0u32;
    loop {
        let take_checkpoint = std::mem::take(&mut checkpoint);
        let attempt = async {
            // Nothing new starts while the human holds the execution.
            {
                let _between = ctx.control.between_steps();
                ctx.wait_resumed().await;
            }
            if !matches!(step, ResolvedStep::HumanGate(_)) && !ctx.resolved.read_only {
                let ctx = Arc::clone(ctx);
                tokio::task::spawn_blocking(move || ctx.bring_back())
                    .await
                    .unwrap_or_else(|e| Err(EngineError::Invalid(e.to_string())))
                    .map_err(|e| StepFail::Halt(Halt::Fatal(e)))?;
            }
            if take_checkpoint {
                ctx.checkpoint(&id)
                    .await
                    .map_err(|e| StepFail::Halt(Halt::Fatal(e)))?;
            }
            ctx.set_step(&id, StepState::Running, None)
                .map_err(|e| StepFail::Halt(Halt::Fatal(e)))?;
            run_once(ctx, scope, step, &id).await
        };
        let guarded = frame.guard(attempt).await;
        ctx.take_restart(&id); // Interrupted before it could go on.
        let outcome = match guarded {
            Ok(outcome) => outcome,
            Err(interrupt) => match settle(ctx, &id, interrupt).await? {
                Settled::Goto(target) => return Ok(Flow::Goto(target)),
                Settled::Cancelled(reason) => Err(StepFail::Failed(reason)),
            },
        };
        let reason = match outcome {
            Ok(StepOutcome::Done) => {
                ctx.set_step(&id, StepState::Succeeded, None)?;
                return Ok(Flow::Next);
            }
            Ok(StepOutcome::Skipped) => {
                ctx.set_step(&id, StepState::Skipped, None)?;
                return Ok(Flow::Next);
            }
            Ok(StepOutcome::Goto(target)) => {
                ctx.set_step(&id, StepState::Succeeded, Some(format!("goto {target}")))?;
                return Ok(Flow::Goto(target));
            }
            Err(StepFail::Halt(halt)) => {
                let _ = ctx.set_step(&id, StepState::Failed, Some(halt.reason()));
                return Err(halt);
            }
            Err(StepFail::Failed(reason)) => reason,
        };
        ctx.set_step(&id, StepState::Failed, Some(reason.clone()))?;
        if ctx.resolved.read_only {
            // Nobody waits for the human here: the one who asked for the review is told.
            return Err(Halt::Failed(if ctx.gave_up_on_answer() {
                INVALID_ANSWER.to_owned()
            } else {
                reason
            }));
        }
        match on_error(step) {
            OnError::Retry(n) if retries < *n => {
                retries += 1;
                restore_for_retry(ctx, &id).await?;
                continue;
            }
            OnError::Goto(target) => return Ok(Flow::Goto(target.clone())),
            OnError::Retry(_) | OnError::AskHuman => {}
        }
        ctx.set_step(&id, StepState::WaitingHuman, Some(reason.clone()))?;
        let prompt = translate(
            "engine.human.step_failure",
            &[("step", id.to_string()), ("reason", reason.clone())],
        );
        // The step is not running while it waits here: only a rewind interrupts it.
        frame.set_cancellable(false);
        let answer = loop {
            let ask = ctx.ask_human(&id, HumanRequestKind::StepFailure, prompt.clone(), None);
            match frame.guard(ask).await {
                Ok(answer) => break answer?,
                Err(interrupt) => match settle(ctx, &id, interrupt).await? {
                    Settled::Goto(target) => return Ok(Flow::Goto(target)),
                    // Sent just before the question: ask again.
                    Settled::Cancelled(_) => {}
                },
            }
        };
        frame.set_cancellable(true);
        match answer {
            HumanAnswer::Retry => {
                restore_for_retry(ctx, &id).await?;
            }
            // "Have the agents fix it": an agent gets the failure (and the human's words) and
            // works on top of what the failed attempt left, so nothing is rolled back.
            HumanAnswer::Reply { text } => match fixer(step, siblings) {
                Some(local) => {
                    ctx.put_artifact(
                        scope,
                        &id,
                        HUMAN_FEEDBACK_MD,
                        fix_markdown(&id, &reason, &text).as_bytes(),
                    )?;
                    let target = scope.step_id(local);
                    ctx.set_feedback_target(target.clone());
                    if target != id {
                        return Ok(Flow::Goto(local.to_owned()));
                    }
                }
                None => restore_for_retry(ctx, &id).await?,
            },
            HumanAnswer::Skip | HumanAnswer::Approve { .. } => {
                ctx.set_step(&id, StepState::Skipped, Some(reason))?;
                return Ok(Flow::Next);
            }
            HumanAnswer::Abort | HumanAnswer::Reject { .. } => {
                ctx.set_step(&id, StepState::Failed, Some(reason.clone()))?;
                return Err(Halt::Cancelled(format!(
                    "aborted after step {id} failed: {reason}"
                )));
            }
        }
    }
}

/// The agent step that fixes a failed `step`: the step itself when an agent runs it, else the
/// nearest agent step before it in `siblings`. `None` when no agent can take the fix.
fn fixer<'a>(step: &'a ResolvedStep, siblings: &'a [ResolvedStep]) -> Option<&'a str> {
    if matches!(step, ResolvedStep::Agent(_)) {
        return Some(step.id());
    }
    let at = siblings.iter().position(|s| s.id() == step.id())?;
    siblings[..at]
        .iter()
        .rev()
        .find(|s| matches!(s, ResolvedStep::Agent(_)))
        .map(ResolvedStep::id)
}

/// The `human_feedback.md` of "have the agents fix it": what failed, then the human's words.
fn fix_markdown(step: &StepId, reason: &str, text: &str) -> String {
    let mut out = format!(
        "# Human feedback\n\nThe step `{step}` failed. Fix the cause, then finish your work.\n\n## Failure\n\n```\n{}\n```\n",
        reason.trim_end()
    );
    if !text.trim().is_empty() {
        out.push_str(&format!(
            "\n## Message from the user\n\n{}\n",
            text.trim_end()
        ));
    }
    out
}

/// A retry starts again from the checkpoint taken before the step.
async fn restore_for_retry(ctx: &ExecutionCtx, step: &StepId) -> Result<(), EngineError> {
    if ctx.rollback_blocked() {
        tracing::warn!(execution = %ctx.id, %step, "retry without rollback: other executions share the branch");
        return Ok(());
    }
    ctx.restore_settled(step).await
}
