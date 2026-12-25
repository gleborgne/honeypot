//! `submit_verdict`.

use std::sync::Arc;

use honeypot_core::review_guide::PointVerdict;

use crate::artifacts::VERDICT;
use crate::execution::ctx::ExecutionCtx;

use super::ops::{CallerView, internal};
use super::{CriterionVerdict, ToolError, ToolResponse, Verdict, VerdictRecord, remarks};

/// What the agent gave.
pub(super) struct Given {
    pub verdict: Verdict,
    pub points: Vec<String>,
    pub criteria: Vec<CriterionVerdict>,
    pub checked: Vec<PointVerdict>,
    pub remarks: Vec<serde_json::Value>,
}

/// A review says something of every criterion, by its number, and once.
fn each_judged_once(criteria: &[CriterionVerdict], known: usize) -> Result<(), ToolError> {
    let mut given: Vec<Option<u32>> = criteria.iter().map(|c| c.id).collect();
    given.sort_unstable();
    if given.into_iter().eq((1..).map(Some).take(known)) {
        return Ok(());
    }
    Err(ToolError::invalid(match known {
        0 => "this task has no success criterion: leave `criteria` out".to_owned(),
        last => format!("`criteria` must hold each success criterion once, from `id` 1 to {last}"),
    }))
}

fn record_of(
    ctx: &ExecutionCtx,
    caller: &CallerView,
    given: Given,
) -> Result<VerdictRecord, ToolError> {
    let known = &ctx.task.success_criteria;
    let mut criteria = given.criteria;
    for criterion in &mut criteria {
        criterion.named_by(known)?;
    }
    if ctx.resolved.read_only {
        each_judged_once(&criteria, known.len())?;
    }
    let me = &caller.info;
    let step = me.step.as_str();
    Ok(VerdictRecord {
        verdict: given.verdict,
        points: given.points,
        criteria,
        checked: given.checked,
        remarks: remarks::read(given.remarks, known.len())?,
        agent: me.name.clone(),
        step: me.step.clone(),
        step_local: step
            .strip_prefix(caller.scope.prefix.as_str())
            .unwrap_or(step)
            .to_owned(),
    })
}

pub(super) fn submit(
    ctx: &Arc<ExecutionCtx>,
    caller: &CallerView,
    given: Given,
) -> Result<ToolResponse, ToolError> {
    // A reviewer is asked again once: then its review failed, whatever it says.
    let counted = ctx.resolved.read_only;
    if counted && ctx.gave_up_on_answer() {
        return Err(ToolError::refused("this review is over: end your turn"));
    }
    let record = match record_of(ctx, caller, given) {
        Ok(record) => record,
        Err(e) if counted => {
            let then = if ctx.wrong_answer() {
                "This was the second wrong answer: the review failed. End your turn."
            } else {
                "Nothing was kept. Call `submit_verdict` again, corrected: you have one more try."
            };
            return Err(ToolError::invalid(format!("{}. {then}", e.message)));
        }
        Err(e) => return Err(e),
    };
    let json = serde_json::to_vec_pretty(&record).map_err(internal)?;
    ctx.put_artifact(&caller.scope, &caller.info.step, VERDICT, &json)?;
    ctx.record_verdict(record);
    Ok(ToolResponse::Ok)
}
