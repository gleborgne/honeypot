//! The `agent` and `supervised` steps, and the run of a sub-agent.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use honeypot_config::resolve::{ResolvedAgent, ResolvedAgentStep, ResolvedSupervisedStep};
use honeypot_core::StepId;
use tokio::task::AbortHandle;

use crate::artifacts::HUMAN_FEEDBACK_MD;
use crate::tools::{AgentStatus, Role, SubAgentResult};

use crate::execution::ctx::{ExecutionCtx, NewAgent, Registered, Scope, min_limit};
use crate::execution::flow::{Halt, StepFail, StepOutcome, StepResult};
use crate::execution::hand_back;
use crate::execution::planned::{self, Led};
use crate::execution::restart::{self, Restart};
use crate::execution::review::NO_VERDICT;
use crate::execution::team::{Crew, Ending, Needs, Team};

use super::outputs::{adopt_bare_outputs, missing_outputs};
use super::prompt::{build_prompt, feedback_bytes};
use super::{AgentOutcome, AgentRun, Reminder, Trace, run_with_fallback};

/// Why agents are stopped with the one that created them.
pub(crate) const PARENT_ENDED: &str = "stopped: the agent that created it is over";

/// The inputs of a step for this attempt: those of the recipe, and what the human said when a
/// rejection sent the run back to it.
fn inputs_for_attempt<'a>(
    ctx: &ExecutionCtx,
    scope: &Scope,
    id: &StepId,
    declared: impl Iterator<Item = &'a str>,
) -> Vec<String> {
    let mut inputs: Vec<String> = declared.map(str::to_owned).collect();
    if ctx.take_feedback_target(id)
        && scope.artifacts.exists(HUMAN_FEEDBACK_MD)
        && !inputs.iter().any(|i| i == HUMAN_FEEDBACK_MD)
    {
        inputs.push(HUMAN_FEEDBACK_MD.to_owned());
    }
    inputs
}

// ---------------------------------------------------------------------------
// agent step
// ---------------------------------------------------------------------------

/// What the agents of an `agent` step may create.
pub(super) fn step_crew(ctx: &ExecutionCtx, scope: &Scope) -> Crew {
    Crew {
        allowed: ctx.resolved.agents.clone(),
        recipe: false,
        planned: false,
        max_agents: scope.max_agents,
    }
}

pub(crate) async fn agent_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedAgentStep,
    id: &StepId,
) -> StepResult {
    let inputs = inputs_for_attempt(ctx, scope, id, step.input.iter());
    let outputs: Vec<String> = step.output.iter().map(str::to_owned).collect();
    ctx.materialize(scope, inputs.iter().map(String::as_str))?;
    let crew = Arc::new(step_crew(ctx, scope));
    let prompt = build_prompt(
        ctx,
        scope,
        &step.agent,
        &inputs,
        &outputs,
        crew.open_at(0),
        None,
    );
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
        needs: Needs::default(),
        runs_on: Default::default(),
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
        epilogue: false,
        trace: Trace::asked(ctx, feedback_bytes(scope, &inputs)),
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
            } else if ctx.resolved.read_only {
                Err(StepFail::Failed(NO_VERDICT.to_owned()))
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

/// What the agents of a `supervised` step may create.
pub(super) fn supervised_crew(step: &ResolvedSupervisedStep, scope: &Scope) -> Crew {
    Crew {
        allowed: step.allowed_agents.clone(),
        recipe: true,
        planned: false,
        max_agents: min_limit(step.max_agents, scope.max_agents),
    }
}

pub(crate) async fn supervised_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedSupervisedStep,
    id: &StepId,
) -> StepResult {
    let inputs = inputs_for_attempt(ctx, scope, id, step.input.iter());
    let outputs: Vec<String> = step.output.iter().map(str::to_owned).collect();
    ctx.materialize(scope, inputs.iter().map(String::as_str))?;
    let limit = min_limit(step.max_agents, scope.max_agents);
    let interrupted = ctx.take_restart(id);
    let planned = !step.seats.is_empty() && !planned::is_over(ctx, id, interrupted.is_some());
    let mut instructions = if planned {
        planned::instructions(limit)
    } else {
        supervisor_instructions(step, limit)
    };
    if interrupted.is_none()
        && let Some(notice) = restart::runs_note(ctx.task.started_runs.iter())
    {
        instructions.push('\n');
        instructions.push_str(notice.trim_end());
        instructions.push('\n');
    }
    let crew = Arc::new(Crew {
        planned,
        ..supervised_crew(step, scope)
    });
    let prompt = build_prompt(
        ctx,
        scope,
        &step.supervisor,
        &inputs,
        &outputs,
        crew.open_at(0),
        Some(&instructions),
    );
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
        needs: Needs::default(),
        runs_on: Default::default(),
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
        epilogue: false,
        trace: Trace::asked(ctx, feedback_bytes(scope, &inputs)),
    };
    if let Some(interrupted) = &interrupted {
        restart::go_on(ctx, scope, &mut run, &crew, interrupted);
    }
    if crew.planned {
        return planned_step(ctx, scope, step, run).await;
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

/// The rest of a supervised step whose agents come from a plan (see `planned`).
async fn planned_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedSupervisedStep,
    mut run: AgentRun,
) -> StepResult {
    let id = run.step.clone();
    let agents = planned::open_seats(ctx, &run.id, step, &id).await?;
    run.prompt.push_str(&agents);
    let led = planned::lead(ctx, &mut run).await;
    ctx.stop_descendants(&run.id, PARENT_ENDED).await;
    ctx.release_all_claims(&run.id);
    let (status, result) = match led {
        Ok(Led::ByItself) => {
            adopt_bare_outputs(ctx, scope, &id, &run.id, &run.outputs)?;
            (AgentStatus::Succeeded, Ok(StepOutcome::Done))
        }
        Ok(Led::Alone) => (AgentStatus::Failed, Ok(StepOutcome::Done)),
        Ok(Led::Aborted(reason)) => {
            let halt = StepFail::Halt(Halt::Cancelled(reason));
            (AgentStatus::Failed, Err(halt))
        }
        Err(e) => (AgentStatus::Failed, Err(e.into())),
    };
    ctx.set_agent_status(&run.id, status);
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
    let (crew, depth) = ctx
        .with_agent(&registered.id, |e| (Arc::clone(&e.crew), e.depth))
        .unwrap_or_default();
    let trace = Trace::asked(&ctx, prompt.len());
    let prompt = format!("{}\n\n{}", prompt.trim_end(), hand_back::ASK);
    let mut run = AgentRun {
        workdir: registered.workdir,
        id: registered.id,
        slot: registered.slot,
        team: registered.team,
        prompt: build_prompt(
            &ctx,
            scope,
            &agent,
            &[],
            &[],
            crew.open_at(depth),
            Some(&prompt),
        ),
        agent,
        step,
        role: Role::SubAgent,
        outputs: Vec::new(),
        reminder: Reminder::default(),
        restart,
        heard: AtomicBool::new(false),
        epilogue: false,
        trace,
    };
    tokio::spawn(async move {
        let outcome = planned::play_seat(&ctx, &mut run).await;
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
        let hand_back = ctx.close_hand_back(&run.id).filter(|_| succeeded);
        if succeeded {
            ctx.result_answers(&run.id);
        }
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
            hand_back,
        });
        parent.has_news();
    })
    .abort_handle()
}
