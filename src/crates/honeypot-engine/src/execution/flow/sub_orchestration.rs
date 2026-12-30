//! The `orchestration` step: a sub-orchestration and its input and output contract.

use std::sync::Arc;

use honeypot_config::resolve::ResolvedSubOrchestrationStep;
use honeypot_core::StepId;

use crate::artifacts::{EXECUTION_DIFF, TASK_MD};

use crate::execution::ctx::{ExecutionCtx, Scope};

use super::{Flow, StepFail, StepOutcome, StepResult, run_steps};

// ---------------------------------------------------------------------------
// orchestration (sub-orchestration)
// ---------------------------------------------------------------------------

pub(super) async fn sub_orchestration_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    step: &ResolvedSubOrchestrationStep,
    id: &StepId,
) -> StepResult {
    let _nested = ctx.control.nested();
    let child = scope.child(&step.id, step.scope.max_agents);
    // Input contract: copy the mapped parent artifacts into the child's namespace.
    for (child_name, parent_name) in &step.scope.input_mapping {
        ctx.materialize(scope, [parent_name.as_str()])?;
        if !scope.artifacts.exists(parent_name) {
            return Err(StepFail::Failed(format!(
                "input {parent_name:?} of sub-orchestration {:?} does not exist",
                step.scope.name
            )));
        }
        if matches!(child_name.as_str(), TASK_MD | EXECUTION_DIFF) {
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
        if matches!(output.as_str(), TASK_MD | EXECUTION_DIFF) {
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
