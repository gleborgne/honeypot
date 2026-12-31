//! What the menu of a task offers. The Board says it with each row, so that the menu of a card
//! opens without asking anything more; each action is checked again when it is asked.

use honeypot_core::ExecutionStatus;
use honeypot_view::board::Row;

use super::task::{allows, can_plan, can_start};
use super::{credit, planning, shelf};
use crate::caller::Pc;
use crate::dto::{ControlKind, TaskMenu};

/// `run`: the run the menu is about, and where it stands.
pub(super) fn of(pc: &Pc<'_>, row: &Row, run: Option<(String, ExecutionStatus)>) -> TaskMenu {
    let task = &row.task;
    let (execution, status) = run.unzip();
    let can = |action| status.is_some_and(|status| allows(action, status));
    let open = task.closed_at.is_none();
    TaskMenu {
        project_id: task.project().map(ToString::to_string),
        execution,
        credit: credit::of_task(pc, row),
        can_start: can_start(task, status),
        can_plan: can_plan(task, status),
        planned: planning::planned(task),
        can_pause: can(ControlKind::Pause),
        can_resume: can(ControlKind::Resume),
        can_cancel: can(ControlKind::Cancel),
        can_close: open && can(ControlKind::Close),
        can_end_and_close: open && can(ControlKind::EndAndClose),
        shelf: shelf::view(row, pc.now),
    }
}

/// From what the Board knows of the last run.
pub(super) fn of_row(pc: &Pc<'_>, row: &Row) -> TaskMenu {
    let run = row.task.latest_execution.as_ref().map(ToString::to_string);
    of(pc, row, run.zip(row.task.status))
}
