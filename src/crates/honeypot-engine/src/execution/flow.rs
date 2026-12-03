//! Step sequencing: `goto`, `on_error`, loops and their `until` conditions,
//! human gates, actions and sub-orchestrations.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use honeypot_config::model::{ActionKind, ExitCondition, ExitMode, GateKind, OnError, OnReject};
use honeypot_config::model::{ActionStep, HumanGateStep};
use honeypot_config::resolve::{ResolvedLoopStep, ResolvedStep, ResolvedSubOrchestrationStep};
use honeypot_core::{ExecutionStatus, HumanAnswer, HumanRequestKind, StepId, StepState};
use honeypot_i18n::translate;

use crate::actions::{PrRequest, PushRequest, run_locked_check, run_shell};
use crate::artifacts::{
    EXECUTION_DIFF, HUMAN_FEEDBACK_MD, SUMMARY_MD, TASK_MD, WORKSTREAMS_MD, json_field,
};
use crate::error::EngineError;

use super::ExecutionOutcome;
use super::agent::{agent_step, supervised_step};
use super::control::{Interrupt, InterruptKind, StepFrame};
use super::ctx::{ExecutionCtx, Scope};

pub(crate) type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Why the execution stops.
#[derive(Debug)]
pub(crate) enum Halt {
    /// Stopped by a human (abort, rejected review).
    Cancelled(String),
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
            Self::Cancelled(r) => r.clone(),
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
    // The parent's report lists its workstreams, whatever the final status (§8, rule 11).
    if let Err(e) = ctx.refresh_summary(true).await {
        tracing::warn!(execution = %ctx.id, error = %e, "cannot add the workstreams to summary.md");
    }
    if let Err(e) = ctx.set_status(status, reason.clone()) {
        tracing::error!(execution = %ctx.id, error = %e, "cannot journal the final status");
    }
    crate::sync::lock(&ctx.services.executions).remove(&ctx.id);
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
            let reason = "cancelled by the human".to_owned();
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
                ctx.restore(&to)?;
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
async fn run_step(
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
    let mut checkpoint = may_write(step);
    let mut retries = 0u32;
    loop {
        let take_checkpoint = std::mem::take(&mut checkpoint);
        let attempt = async {
            // Nothing new starts while the human holds the execution.
            ctx.wait_resumed().await;
            if take_checkpoint {
                ctx.checkpoint(&id)
                    .map_err(|e| StepFail::Halt(Halt::Fatal(e)))?;
            }
            ctx.set_step(&id, StepState::Running, None)
                .map_err(|e| StepFail::Halt(Halt::Fatal(e)))?;
            run_once(ctx, scope, step, &id).await
        };
        let outcome = match frame.guard(attempt).await {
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
        match on_error(step) {
            OnError::Retry(n) if retries < *n => {
                retries += 1;
                restore_for_retry(ctx, &id)?;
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
                restore_for_retry(ctx, &id)?;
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
                None => restore_for_retry(ctx, &id)?,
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
            "\n## Message from the human\n\n{}\n",
            text.trim_end()
        ));
    }
    out
}

/// A retry starts again from the checkpoint taken before the step.
fn restore_for_retry(ctx: &ExecutionCtx, step: &StepId) -> Result<(), EngineError> {
    if ctx.rollback_blocked() {
        tracing::warn!(execution = %ctx.id, %step, "retry without rollback: other executions share the branch");
        return Ok(());
    }
    ctx.restore(step)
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

// ---------------------------------------------------------------------------
// human_gate
// ---------------------------------------------------------------------------

fn feedback_markdown(text: &str) -> String {
    format!("# Human feedback\n\n{}\n", text.trim_end())
}

async fn gate_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    gate: &HumanGateStep,
    id: &StepId,
) -> StepResult {
    let names: Vec<&str> = gate.show.iter().collect();
    ctx.materialize(scope, names.iter().copied()).await?;
    let listing = if names.is_empty() {
        "-".to_owned()
    } else {
        names
            .iter()
            .map(|n| scope.artifacts.path(n).display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (kind, key) = match gate.kind {
        GateKind::Review => (HumanRequestKind::Review, "engine.human.review"),
        GateKind::Question => (HumanRequestKind::Question, "engine.human.question"),
    };
    let prompt = translate(key, &[("step", id.to_string()), ("artifacts", listing)]);
    loop {
        ctx.set_step(id, StepState::WaitingHuman, None)?;
        let answer = ctx
            .ask_human(id, kind, prompt.clone(), None)
            .await
            .map_err(Halt::Fatal)?;
        match answer {
            HumanAnswer::Approve { .. } => return Ok(StepOutcome::Done),
            HumanAnswer::Reply { text } => {
                ctx.put_artifact(
                    scope,
                    id,
                    HUMAN_FEEDBACK_MD,
                    feedback_markdown(&text).as_bytes(),
                )?;
                return Ok(StepOutcome::Done);
            }
            HumanAnswer::Reject { feedback } => {
                ctx.put_artifact(
                    scope,
                    id,
                    HUMAN_FEEDBACK_MD,
                    feedback_markdown(&feedback).as_bytes(),
                )?;
                return match &gate.on_reject {
                    OnReject::Abort => Err(Halt::Cancelled(format!("rejected at {id}")).into()),
                    OnReject::Goto(target) => {
                        let target_id = scope.step_id(target);
                        if gate.rollback {
                            if ctx.rollback_blocked() {
                                tracing::warn!(execution = %ctx.id, step = %id, "rollback refused: other executions share the branch");
                            } else {
                                ctx.restore(&target_id).map_err(Halt::Fatal)?;
                            }
                        }
                        ctx.set_feedback_target(target_id);
                        Ok(StepOutcome::Goto(target.clone()))
                    }
                };
            }
            HumanAnswer::Skip => return Ok(StepOutcome::Skipped),
            HumanAnswer::Retry => continue,
            HumanAnswer::Abort => {
                return Err(Halt::Cancelled(format!("aborted at {id}")).into());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// loop
// ---------------------------------------------------------------------------

async fn loop_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedLoopStep,
    id: &StepId,
) -> StepResult {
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

async fn exit_reached(ctx: &Arc<ExecutionCtx>, scope: &Scope, exit: &LoopExit) -> bool {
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

// ---------------------------------------------------------------------------
// action
// ---------------------------------------------------------------------------

async fn action_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    action: &ActionStep,
    id: &StepId,
) -> StepResult {
    match action.action {
        ActionKind::RunCommand => {
            let command = action
                .command
                .as_deref()
                .ok_or_else(|| StepFail::Failed("run_command needs a command".to_owned()))?;
            let dir = ctx.workspace.dir_for(action.repo.as_deref())?;
            let out = run_shell(command, &dir).await?;
            if let Some(name) = action.output.iter().next() {
                ctx.put_artifact(scope, id, name, out.stdout.as_bytes())?;
            }
            if out.success() {
                Ok(StepOutcome::Done)
            } else {
                Err(StepFail::Failed(format!(
                    "command exited with {:?}: {}",
                    out.exit_code,
                    out.tail()
                )))
            }
        }
        ActionKind::RunChecks => run_checks_step(ctx, scope, action, id).await,
        ActionKind::Notify => {
            let message = action
                .command
                .clone()
                .unwrap_or_else(|| translate("engine.notify.step", &[("step", id.to_string())]));
            ctx.emit(crate::events::EngineEvent::Notification {
                execution: ctx.id.clone(),
                step: id.clone(),
                message,
            });
            Ok(StepOutcome::Done)
        }
        ActionKind::GitPush => {
            for repo in target_repos(ctx, action)? {
                let request = PushRequest {
                    execution: ctx.id.clone(),
                    repo: repo.name.clone(),
                    workdir: repo.workdir.clone(),
                    branch: repo.branch.clone(),
                };
                ctx.services
                    .git_host
                    .push(&request)
                    .await
                    .map_err(|e| StepFail::Failed(format!("git push of {}: {e}", repo.name)))?;
            }
            Ok(StepOutcome::Done)
        }
        ActionKind::CreatePr => {
            if scope.artifacts == ctx.root_scope.artifacts {
                ctx.refresh_summary(false).await?;
            }
            let body = if scope.artifacts.exists(SUMMARY_MD) {
                scope.artifacts.read_to_string(SUMMARY_MD)?
            } else {
                ctx.task.description.clone()
            };
            let mut urls = Vec::new();
            for repo in target_repos(ctx, action)? {
                let request = PrRequest {
                    execution: ctx.id.clone(),
                    repo: repo.name.clone(),
                    workdir: repo.workdir.clone(),
                    branch: repo.branch.clone(),
                    title: ctx.task.title.clone(),
                    body: body.clone(),
                };
                let pr = ctx
                    .services
                    .git_host
                    .create_pr(&request)
                    .await
                    .map_err(|e| StepFail::Failed(format!("pull request of {}: {e}", repo.name)))?;
                urls.push(pr.url);
            }
            if let Some(name) = action.output.iter().next() {
                ctx.put_artifact(scope, id, name, urls.join("\n").as_bytes())?;
            }
            Ok(StepOutcome::Done)
        }
        ActionKind::WaitCi => Err(StepFail::Failed("wait_ci is not supported yet".to_owned())),
    }
}

/// Lines of output kept per check in the `run_checks` report (the tail).
const CHECK_REPORT_LINES: usize = 200;

/// `run_checks`: every declared check of the target repositories (all, or those named by
/// `checks:`), in name order, under the per-repository check lock. All checks run even if
/// one fails; the step then fails and lists the failing ones.
async fn run_checks_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    action: &ActionStep,
    id: &StepId,
) -> StepResult {
    use std::fmt::Write as _;

    let repos = target_repos(ctx, action)?;
    // A named check that no target repository declares is a step failure.
    for name in &action.checks {
        if !repos.iter().any(|r| r.checks.contains_key(name)) {
            return Err(StepFail::Failed(format!(
                "no target repository declares the check {name:?}"
            )));
        }
    }
    let mut report = String::new();
    let mut failed = Vec::new();
    let mut ran = 0usize;
    for repo in &repos {
        // `BTreeMap` iteration is in name order.
        for (name, command) in &repo.checks {
            if !action.checks.is_empty() && !action.checks.contains(name) {
                continue;
            }
            ran += 1;
            let out = run_locked_check(&ctx.services.check_locks, &repo.workdir, command).await?;
            let exit = out
                .exit_code
                .map_or_else(|| "none (killed)".to_owned(), |c| c.to_string());
            let _ = write!(
                report,
                "== repo: {} | check: {name} ==\ncommand: {command}\nexit code: {exit}\n--- output ---\n{}\n\n",
                repo.name,
                out.tail_lines(CHECK_REPORT_LINES)
            );
            if !out.success() {
                failed.push(format!("{}/{name}", repo.name));
            }
        }
    }
    if ran == 0 {
        report.push_str("No checks declared for the target repositories.\n");
    }
    if let Some(name) = action.output.iter().next() {
        ctx.put_artifact(scope, id, name, report.as_bytes())?;
    }
    if failed.is_empty() {
        Ok(StepOutcome::Done)
    } else {
        Err(StepFail::Failed(format!(
            "checks failed: {}",
            failed.join(", ")
        )))
    }
}

fn target_repos(
    ctx: &ExecutionCtx,
    action: &ActionStep,
) -> Result<Vec<crate::workspace::RepoWorkspace>, StepFail> {
    match &action.repo {
        Some(name) => Ok(vec![ctx.workspace.repo(name)?.clone()]),
        None => Ok(ctx.workspace.repos().to_vec()),
    }
}

// ---------------------------------------------------------------------------
// orchestration (sub-orchestration)
// ---------------------------------------------------------------------------

async fn sub_orchestration_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedSubOrchestrationStep,
    id: &StepId,
) -> StepResult {
    let child = scope.child(&step.id, step.scope.max_agents);
    // Input contract: copy the mapped parent artifacts into the child's namespace.
    for (child_name, parent_name) in &step.scope.input_mapping {
        ctx.materialize(scope, [parent_name.as_str()]).await?;
        if !scope.artifacts.exists(parent_name) {
            return Err(StepFail::Failed(format!(
                "input {parent_name:?} of sub-orchestration {:?} does not exist",
                step.scope.name
            )));
        }
        if matches!(
            child_name.as_str(),
            TASK_MD | EXECUTION_DIFF | WORKSTREAMS_MD
        ) {
            continue;
        }
        child
            .artifacts
            .copy_from(&scope.artifacts, parent_name, child_name)?;
        ctx.append(honeypot_core::ExecutionEvent::ArtifactWritten {
            step: id.clone(),
            name: child.artifacts.journal_name(child_name),
        })?;
    }
    match run_steps(ctx, &child, &step.scope.steps, None).await? {
        Flow::Next | Flow::LoopExit => {}
        Flow::Goto(target) => {
            return Err(StepFail::Failed(format!(
                "goto {target:?} leaves sub-orchestration {:?}",
                step.scope.name
            )));
        }
    }
    // Output contract: copy the declared outputs back to the parent.
    let missing: Vec<&str> = step
        .scope
        .outputs
        .iter()
        .map(String::as_str)
        .filter(|o| !child.artifacts.exists(o))
        .collect();
    if !missing.is_empty() {
        return Err(StepFail::Failed(format!(
            "sub-orchestration {:?} did not produce: {}",
            step.scope.name,
            missing.join(", ")
        )));
    }
    for output in &step.scope.outputs {
        if matches!(output.as_str(), TASK_MD | EXECUTION_DIFF | WORKSTREAMS_MD) {
            continue;
        }
        scope
            .artifacts
            .copy_from(&child.artifacts, output, output)?;
        ctx.append(honeypot_core::ExecutionEvent::ArtifactWritten {
            step: id.clone(),
            name: scope.artifacts.journal_name(output),
        })?;
    }
    Ok(StepOutcome::Done)
}
