//! The `human_gate` step.

use std::sync::Arc;

use honeypot_config::model::HumanGateStep;
use honeypot_config::model::{GateKind, OnReject};
use honeypot_core::{HumanAnswer, HumanRequestKind, StepId, StepState};
use honeypot_i18n::translate;

use crate::artifacts::HUMAN_FEEDBACK_MD;

use crate::execution::agent::adopt_bare;
use crate::execution::ctx::{ExecutionCtx, Question, Scope};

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
    for name in &names {
        adopt_bare(ctx, scope, id, name)?;
    }
    let (written, missing): (Vec<&str>, Vec<&str>) =
        names.iter().partition(|n| scope.artifacts.exists(n));
    let listing: Vec<String> = written
        .iter()
        .map(|n| scope.artifacts.path(n).display().to_string())
        .collect();
    let missing: Vec<String> = missing.into_iter().map(str::to_owned).collect();
    let (kind, key, nothing) = match gate.kind {
        GateKind::Review => (
            HumanRequestKind::Review,
            "engine.human.review",
            "engine.human.review_nothing",
        ),
        GateKind::Question => (
            HumanRequestKind::Question,
            "engine.human.question",
            "engine.human.question_nothing",
        ),
    };
    let step = ("step", id.to_string());
    let prompt = match listing.is_empty() {
        true => translate(nothing, &[step]),
        false => translate(key, &[step, ("artifacts", listing.join(", "))]),
    };
    loop {
        ctx.set_step(id, StepState::WaitingHuman, None)?;
        ctx.wait_at_gate(id).await.map_err(Halt::Fatal)?;
        let question = Question {
            kind,
            prompt: prompt.clone(),
            options: Vec::new(),
            missing: missing.clone(),
        };
        let answer = ctx
            .ask_human_as(id, None, question, None)
            .await
            .map_err(Halt::Fatal)?;
        match answer {
            HumanAnswer::Approve { comment } => {
                let last = ctx
                    .resolved
                    .root
                    .steps
                    .last()
                    .is_some_and(|step| step.id() == id.as_str());
                if let Some(text) = comment.filter(|text| !last && !text.trim().is_empty()) {
                    ctx.put_artifact(
                        scope,
                        id,
                        HUMAN_FEEDBACK_MD,
                        feedback_markdown(&text).as_bytes(),
                    )?;
                }
                return Ok(StepOutcome::Done);
            }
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
                                ctx.restore_settled(&target_id).await.map_err(Halt::Fatal)?;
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
