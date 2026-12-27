//! A task that waits because an account has no credit left: which account, until when, and what
//! makes it go on.
//!
//! The run does not start again by itself when the credit is back: the engine waits until somebody
//! asks to try again, or until another account takes over. The sentence never promises more.

use honeypot_core::ExecutionStatus;
use honeypot_core::projection::WaitReason;
use honeypot_i18n::tr;
use honeypot_view::accounts::run_out_of_credit;
use honeypot_view::board::{Row, Say, SayKind};
use jiff::tz::TimeZone;

use crate::caller::Pc;

/// What to say in place of `say`; `None`: this is not what the task waits for.
pub(super) fn sentence(pc: &Pc<'_>, row: &Row, say: &Say) -> Option<String> {
    let agents = &row.task.glance.agents;
    let out = row.task.status == Some(ExecutionStatus::PausedQuota)
        || agents.iter().any(|a| a.wait == Some(WaitReason::Quota));
    // With a `lead`, it speaks of forgotten points.
    if !out || say.kind != SayKind::Wait || say.lead.is_some() {
        return None;
    }
    let account = account(pc, row).unwrap_or_else(|| tr("mobile_gateway.credit.none"));
    Some(format!("{account} {}", tr("mobile_gateway.credit.then")))
}

/// "Claude has no credit left: back today 14:30."
fn account(pc: &Pc<'_>, row: &Row) -> Option<String> {
    let accounts = pc.accounts().ok()?;
    let runs = pc.task_agents(&row.task.id).ok()?;
    let latest = row.task.latest_execution.as_ref()?;
    let run = runs.iter().find(|run| &run.execution == latest)?;
    let out = run_out_of_credit(&accounts, run, pc.now, &TimeZone::system());
    out.into_iter().next().map(|out| out.title)
}
