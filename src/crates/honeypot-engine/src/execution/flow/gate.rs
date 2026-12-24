//! The `human_gate` step.

use std::sync::Arc;

use honeypot_config::model::HumanGateStep;
use honeypot_config::model::{GateKind, OnReject};
use honeypot_core::{HumanAnswer, HumanRequestKind, StepId, StepState};
use honeypot_i18n::translate;

use crate::artifacts::HUMAN_FEEDBACK_MD;

use crate::execution::ctx::{ExecutionCtx, Scope};

use super::{Halt, StepOutcome, StepResult};

// ---------------------------------------------------------------------------
// human_gate
// ---------------------------------------------------------------------------

fn feedback_markdown(text: &str) -> String {
    format!("# Human feedback\n\n{}\n", text.trim_end())
}

pub(super) async fn gate_step(
    ctx: &Arc<ExecutionCtx>,
    scope: &Scope,
    gate: &HumanGateStep,
    id: &StepId,
) -> StepResult {
    let names: Vec<&str> = gate.show.iter().collect();
    ctx.materialize(scope, names.iter().copied())?;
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
        ctx.wait_at_gate(id).map_err(Halt::Fatal)?;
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
