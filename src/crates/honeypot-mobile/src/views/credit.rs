//! A task that waits because an account has no credit left: which account, until when, and what
//! makes it go on.
//!
//! The run does not start again by itself when the credit is back: the engine waits until somebody
//! asks to try again, or until another account takes over. The sentence never promises more.

use honeypot_client::ChatDetail;
use honeypot_core::ExecutionStatus;
use honeypot_core::projection::WaitReason;
use honeypot_core::{ChatId, TaskId};
use honeypot_i18n::tr;
use honeypot_view::accounts::{OutOfCredit, chat_out_of_credit, run_out_of_credit};
use honeypot_view::board::{Row, Say, SayKind};
use jiff::tz::TimeZone;

use super::board::row_of;
use crate::caller::Pc;
use crate::dto::{CreditAccount, CreditBody, CreditView};
use crate::refusal::{Answer, Refusal};

/// What to say in place of `say`; `None`: this is not what the task waits for.
pub(super) fn sentence(pc: &Pc<'_>, row: &Row, say: &Say) -> Option<String> {
    // With a `lead`, it speaks of forgotten points.
    if !is_out(row) || say.kind != SayKind::Wait || say.lead.is_some() {
        return None;
    }
    let account = account(pc, row).map(|out| out.title);
    let account = account.unwrap_or_else(|| tr("mobile_gateway.credit.none"));
    Some(format!("{account} {}", tr("mobile_gateway.credit.then")))
}

fn is_out(row: &Row) -> bool {
    let agents = &row.task.glance.agents;
    row.task.status == Some(ExecutionStatus::PausedQuota)
        || agents.iter().any(|a| a.wait == Some(WaitReason::Quota))
}

fn account(pc: &Pc<'_>, row: &Row) -> Option<OutOfCredit> {
    let accounts = pc.accounts().ok()?;
    let runs = pc.task_agents(&row.task.id).ok()?;
    let latest = row.task.latest_execution.as_ref()?;
    let run = runs.iter().find(|run| &run.execution == latest)?;
    let out = run_out_of_credit(&accounts, run, pc.now, &TimeZone::system());
    out.into_iter().next()
}

fn shown(out: OutOfCredit, can_retry: bool) -> CreditView {
    let others = out.others.into_iter().map(|other| CreditAccount {
        quota: other.quota,
        name: other.name,
        level: other.level,
        ready: other.ready,
    });
    CreditView {
        quota: out.quota,
        title: out.title,
        help: match can_retry {
            true => out.help,
            false => format!("{} {}", out.help, tr("ui.accounts.out.chat")),
        },
        can_retry,
        others: others.collect(),
    }
}

/// `None`: the task does not wait for credit.
pub(super) fn of_task(pc: &Pc<'_>, row: &Row) -> Option<CreditView> {
    let out = is_out(row).then(|| account(pc, row)).flatten()?;
    Some(shown(out, true))
}

pub(super) fn of_chat(pc: &Pc<'_>, chat: &ChatDetail) -> Option<CreditView> {
    chat.live.filter(|live| live.out_of_credit)?;
    let quota = chat.conversation.quota.as_deref();
    let accounts = pc.accounts().ok()?;
    let zone = TimeZone::system();
    let out = chat_out_of_credit(&accounts, quota, chat.live.as_ref(), pc.now, &zone)?;
    Some(shown(out, false))
}

/// The account that takes over, when it is still one of those shown.
fn next_account<'a>(credit: &CreditView, body: &'a CreditBody) -> Answer<Option<&'a str>> {
    let moved = || Refusal::conflict("state_changed");
    if credit.quota != body.quota {
        return Err(moved());
    }
    let Some(to) = &body.to else {
        return Ok(None);
    };
    let mut others = credit.others.iter();
    let ready = others.any(|other| other.quota == *to && other.ready);
    ready.then_some(Some(to.as_str())).ok_or_else(moved)
}

pub(crate) fn go_on(pc: &Pc<'_>, id: &TaskId, body: &CreditBody) -> Answer<()> {
    let row = row_of(pc, id)?.ok_or_else(Refusal::not_found)?;
    let moved = || Refusal::conflict("state_changed");
    let credit = of_task(pc, &row).ok_or_else(moved)?;
    match next_account(&credit, body)? {
        None => pc.retry_quota(&credit.quota)?,
        Some(to) => {
            let run = row.task.latest_execution.as_ref().ok_or_else(moved)?;
            pc.switch_run_account(run, to)?;
        }
    }
    Ok(())
}

pub(crate) fn chat_goes_on(pc: &Pc<'_>, id: &ChatId, body: &CreditBody) -> Answer<()> {
    let credit = of_chat(pc, &pc.chat(id)?);
    let credit = credit.ok_or_else(|| Refusal::conflict("state_changed"))?;
    let to = next_account(&credit, body)?.ok_or_else(Refusal::bad_request)?;
    pc.switch_chat_account(id, to)?;
    Ok(())
}
