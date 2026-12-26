//! Step sequencing: `goto`, `on_error`, loops and their `until` conditions,
//! human gates, actions and sub-orchestrations.

mod action;
mod gate;
mod loops;
mod step;
mod sub_orchestration;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use honeypot_config::model::{ExitCondition, ExitMode};
use honeypot_config::resolve::ResolvedStep;
use honeypot_core::{ExecutionStatus, StepId};

use crate::error::EngineError;

use super::ExecutionOutcome;
use super::agent::{agent_step, supervised_step};
use super::ctx::{ExecutionCtx, Scope};

use action::action_step;
use gate::gate_step;
use loops::{exit_reached, loop_step};
use step::run_step;
use sub_orchestration::sub_orchestration_step;

pub(crate) type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Why the execution stops.
#[derive(Debug)]
pub(crate) enum Halt {
    /// Stopped by a human (abort, rejected review).
    Cancelled(String),
    /// A run that asks nobody what to do next.
    Failed(String),
    /// The engine itself failed (journal, disk).
    Fatal(EngineError),
}

impl From<EngineError> for Halt {
    fn from(e: EngineError) -> Self {
        Self::Fatal(e)
    }
}

impl Halt {
    fn reason(&self) -> String {
        match self {
            Self::Cancelled(r) | Self::Failed(r) => r.clone(),
            Self::Fatal(e) => e.to_string(),
        }
    }
}

/// What to do after a step (or a list of steps).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Next,
    /// Jump to a step of this list, or of an enclosing one.
    Goto(String),
    /// The `until` conditions of the enclosing loop are met.
    LoopExit,
}

#[derive(Debug)]
pub(crate) enum StepOutcome {
    Done,
    Skipped,
    Goto(String),
}

/// A failed attempt of a step: `Failed` goes through `on_error`, `Halt` stops.
#[derive(Debug)]
pub(crate) enum StepFail {
    Failed(String),
    Halt(Halt),
}

impl From<EngineError> for StepFail {
    fn from(e: EngineError) -> Self {
        Self::Failed(e.to_string())
    }
}

impl From<honeypot_workspace::WorkspaceError> for StepFail {
    fn from(e: honeypot_workspace::WorkspaceError) -> Self {
        Self::Failed(e.to_string())
    }
}

impl From<Halt> for StepFail {
    fn from(h: Halt) -> Self {
        Self::Halt(h)
    }
}

pub(crate) type StepResult = Result<StepOutcome, StepFail>;

/// Exit conditions of the loop that encloses a list of steps.
pub(crate) struct LoopExit {
    step: StepId,
    /// Verdicts given before the loop started do not count.
    mark: u64,
    until: Vec<ExitCondition>,
    mode: ExitMode,
}

/// Runs the whole execution, then journals its final status.
pub(crate) async fn drive(ctx: Arc<ExecutionCtx>) -> ExecutionOutcome {
    drive_from(ctx, 0).await
}

/// Runs the execution from its top-level step `start` (a resumed execution skips the
/// steps that already succeeded), then journals its final status.
pub(crate) async fn drive_from(ctx: Arc<ExecutionCtx>, start: usize) -> ExecutionOutcome {
    let root = ctx.root_scope.clone();
    let result = run_steps_from(&ctx, &root, &ctx.resolved.root.steps, None, start).await;
    let (status, reason) = match result {
        Ok(Flow::Next | Flow::LoopExit) => (ExecutionStatus::Succeeded, None),
        Ok(Flow::Goto(target)) => (
            ExecutionStatus::Failed,
            Some(format!("goto to unknown step {target:?}")),
        ),
        Err(Halt::Cancelled(r)) => (ExecutionStatus::Cancelled, Some(r)),
        Err(halt) => (ExecutionStatus::Failed, Some(halt.reason())),
    };
    ctx.shutdown_agents().await;
    ctx.settle_point_marks().await;
    ctx.tell_the_other_runs();
    if let Err(e) = ctx.set_status(status, reason.clone()) {
        tracing::error!(execution = %ctx.id, error = %e, "cannot journal the final status");
    }
    ctx.driver_left();
    ctx.done.send_replace(true);
    ExecutionOutcome { status, reason }
}

/// Runs `steps` in order, following `goto`s inside the list. A `goto` to a step
/// that is not in the list goes up to the caller.
pub(crate) fn run_steps<'a>(
    ctx: &'a Arc<ExecutionCtx>,
    scope: &'a Scope,
    steps: &'a [ResolvedStep],
    exit: Option<&'a LoopExit>,
) -> BoxFut<'a, Result<Flow, Halt>> {
    run_steps_from(ctx, scope, steps, exit, 0)
}

/// [`run_steps`] starting at the step of index `start`.
fn run_steps_from<'a>(
    ctx: &'a Arc<ExecutionCtx>,
    scope: &'a Scope,
    steps: &'a [ResolvedStep],
    exit: Option<&'a LoopExit>,
    start: usize,
) -> BoxFut<'a, Result<Flow, Halt>> {
    Box::pin(async move {
        let mut i = start;
        while let Some(step) = steps.get(i) {
            match run_step(ctx, scope, step, steps).await? {
                Flow::Next | Flow::LoopExit => i += 1,
                Flow::Goto(target) => match steps.iter().position(|s| s.id() == target) {
                    Some(j) => {
                        i = j;
                        continue;
                    }
                    None => return Ok(Flow::Goto(target)),
                },
            }
            if let Some(exit) = exit
                && exit_reached(ctx, scope, exit).await
            {
                return Ok(Flow::LoopExit);
            }
        }
        Ok(Flow::Next)
    })
}

async fn run_once(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedStep,
    id: &StepId,
) -> StepResult {
    match step {
        ResolvedStep::Agent(s) => agent_step(ctx, scope, s, id).await,
        ResolvedStep::HumanGate(s) => gate_step(ctx, scope, s, id).await,
        ResolvedStep::Supervised(s) => supervised_step(ctx, scope, s, id).await,
        ResolvedStep::Loop(s) => loop_step(ctx, scope, s, id).await,
        ResolvedStep::Action(s) => action_step(ctx, scope, s, id).await,
        ResolvedStep::Orchestration(s) => sub_orchestration_step(ctx, scope, s, id).await,
    }
}
