//! Where a task is put on the Board: aside for a while, pinned, closed, reopened. What is offered
//! follows the rows of the PC (`honeypot_view::row_actions`), and so does what is accepted.

use honeypot_core::{ProjectId, TaskId};
use honeypot_i18n::trn;
use honeypot_view::board::Row;
use honeypot_view::row_actions::{
    RowAction, SNOOZE_HOURS, aside_action, ends_work, pin_action, row_actions,
};
use honeypot_view::viewmodel::relative_when;
use jiff::{SignedDuration, Timestamp, tz::TimeZone};

use super::board::row_of;
use crate::caller::Pc;
use crate::dto::{CloseBody, PinBody, ShelfView, SnoozeBody, SnoozeChoice};
use crate::refusal::{Answer, Refusal};

pub(super) fn view(row: &Row, now: Timestamp) -> ShelfView {
    let (aside, pin) = (aside_action(row), pin_action(row));
    let snooze = SNOOZE_HOURS.map(|hours| SnoozeChoice {
        hours,
        label: trn("ui.snooze.hours", hours),
        back: relative_when(
            now + SignedDuration::from_hours(hours.into()),
            now,
            &TimeZone::system(),
        ),
    });
    ShelfView {
        snooze: match aside {
            Some(RowAction::Snooze) => snooze.into(),
            _ => Vec::new(),
        },
        can_wake: aside == Some(RowAction::Unsnooze),
        can_pin: pin == Some(RowAction::Pin),
        can_unpin: pin == Some(RowAction::Unpin),
        can_reopen: row_actions(&row.task).contains(&RowAction::Reopen),
    }
}

fn row(pc: &Pc<'_>, id: &TaskId) -> Answer<Row> {
    row_of(pc, id)?.ok_or_else(Refusal::not_found)
}

fn only_if(offered: bool) -> Answer<()> {
    match offered {
        true => Ok(()),
        false => Err(Refusal::conflict("state_changed")),
    }
}

/// The service finds the task by its id: one without a project too.
fn project(row: &Row) -> ProjectId {
    row.task.project().cloned().unwrap_or_else(|| "".into())
}

pub(crate) fn snooze(pc: &Pc<'_>, id: &TaskId, body: &SnoozeBody) -> Answer<()> {
    let aside = aside_action(&row(pc, id)?);
    match body.hours {
        Some(hours) => {
            if !SNOOZE_HOURS.contains(&hours) {
                return Err(Refusal::bad_request());
            }
            only_if(aside == Some(RowAction::Snooze))?;
            pc.snooze_task(id, hours)?;
        }
        // Back already: what was asked is done.
        None if aside != Some(RowAction::Unsnooze) => {}
        None => pc.unsnooze_task(id)?,
    }
    Ok(())
}

pub(crate) fn pin(pc: &Pc<'_>, id: &TaskId, body: &PinBody) -> Answer<()> {
    only_if(pin_action(&row(pc, id)?).is_some())?;
    pc.pin_task(id, body.on)?;
    Ok(())
}

pub(crate) fn reopen(pc: &Pc<'_>, id: &TaskId) -> Answer<()> {
    let row = row(pc, id)?;
    only_if(row_actions(&row.task).contains(&RowAction::Reopen))?;
    pc.reopen_task(&project(&row), id)?;
    Ok(())
}

/// One task of "Close all": the page asks for them one after the other, as the PC does. One that
/// went back to work since stays: nobody was told that it would stop.
pub(crate) fn close(pc: &Pc<'_>, id: &TaskId, body: &CloseBody) -> Answer<()> {
    let row = row(pc, id)?;
    only_if(row_actions(&row.task).contains(&RowAction::Close) && !ends_work(&row.task))?;
    if !body.confirmed {
        return Err(Refusal::conflict("confirmation_required"));
    }
    pc.close_task(&project(&row), id)?;
    Ok(())
}
