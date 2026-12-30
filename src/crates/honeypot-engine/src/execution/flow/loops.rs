//! The `loop` step and its `until` conditions.

use std::sync::Arc;

use honeypot_config::model::{ExitCondition, ExitMode};
use honeypot_config::resolve::ResolvedLoopStep;
use honeypot_core::{HumanAnswer, HumanRequestKind, StepId, StepState};
use honeypot_i18n::translate;

use crate::actions::run_shell;
use crate::artifacts::json_field;

use crate::execution::ctx::{ExecutionCtx, Scope};

use super::{Flow, Halt, LoopExit, StepOutcome, StepResult, run_steps};

// ---------------------------------------------------------------------------
// loop
// ---------------------------------------------------------------------------

pub(super) async fn loop_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedLoopStep,
    id: &StepId,
) -> StepResult {
    let _nested = ctx.control.nested();
    let exit = LoopExit {
        step: id.clone(),
        mark: ctx.verdict_mark(),
        until: step.until.clone(),
        mode: step.exit,
    };
    ctx.clear_loop_exit(id);
    let mut limit = step.max_iterations.max(1);
    let mut iteration = 0u32;
    loop {
        if iteration >= limit {
            if step.until.is_empty() {
                // A plain repetition: done after its iterations.
                return Ok(StepOutcome::Done);
            }
            ctx.set_step(id, StepState::WaitingHuman, None)?;
            let prompt = translate(
                "engine.human.loop_max",
                &[("step", id.to_string()), ("max", limit.to_string())],
            );
            match ctx
                .ask_human(id, HumanRequestKind::LoopMax, prompt, None)
                .await
                .map_err(Halt::Fatal)?
            {
                HumanAnswer::Retry | HumanAnswer::Reply { .. } => limit += 1,
                HumanAnswer::Approve { .. } | HumanAnswer::Skip => return Ok(StepOutcome::Done),
                HumanAnswer::Abort | HumanAnswer::Reject { .. } => {
                    return Err(Halt::Cancelled(format!("aborted at {id}")).into());
                }
            }
        }
        iteration += 1;
        ctx.set_step(
            id,
            StepState::Running,
            Some(format!("iteration {iteration}")),
        )?;
        match run_steps(ctx, scope, &step.steps, Some(&exit)).await? {
            Flow::LoopExit => {
                ctx.clear_loop_exit(id);
                return Ok(StepOutcome::Done);
            }
            Flow::Goto(target) => return Ok(StepOutcome::Goto(target)),
            Flow::Next => {}
        }
    }
}

pub(super) async fn exit_reached(ctx: &Arc<ExecutionCtx>, scope: &Scope, exit: &LoopExit) -> bool {
    if exit.until.is_empty() {
        return false;
    }
    let mut met = Vec::with_capacity(exit.until.len());
    for condition in &exit.until {
        met.push(condition_met(ctx, scope, exit, condition).await);
    }
    match exit.mode {
        ExitMode::Any => met.iter().any(|m| *m),
        ExitMode::All => met.iter().all(|m| *m),
    }
}

async fn condition_met(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    exit: &LoopExit,
    condition: &ExitCondition,
) -> bool {
    match condition {
        ExitCondition::Verdict { from, equals } => ctx
            .latest_verdict(from, exit.mark)
            .is_some_and(|v| v.verdict.as_str() == equals),
        ExitCondition::Command(command) => {
            match run_shell(command, &ctx.workspace.default_dir()).await {
                Ok(out) => out.success(),
                Err(e) => {
                    tracing::warn!(execution = %ctx.id, error = %e, "exit command failed to run");
                    false
                }
            }
        }
        ExitCondition::Artifact {
            name,
            field,
            equals,
        } => scope
            .artifacts
            .read_to_string(name)
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .is_some_and(|doc| json_field(&doc, field) == Some(equals)),
        ExitCondition::Human => ctx.loop_exit_requested(&exit.step),
    }
}
