//! The points to review across the tasks: what the filter of the Board and the phone show.

use honeypot_client::board::BoardTask;
use honeypot_core::TaskId;
use honeypot_core::projection::{PointState, PointView};
use honeypot_i18n::{tr, trn};
use jiff::Timestamp;

use super::list::{PointRow, Sight, point_row};
use crate::board::linked_text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToCheck {
    /// "5 points to review"; "Everything is reviewed" when there is none: the Board comes back.
    pub title: String,
    pub count: usize,
    /// "It is up to you to say if the work is right."
    pub hint: String,
    /// "Show everything", that leaves the filter.
    pub all: String,
    pub tasks: Vec<TaskToCheck>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskToCheck {
    pub task: TaskId,
    pub title: String,
    pub project: String,
    /// "2 points".
    pub count: String,
    /// "Open the task".
    pub open: String,
    pub rows: Vec<PointRow>,
}

/// Whether the answer of a point waits for the human. A closed task asks for nothing.
fn waits(task: &BoardTask) -> impl Iterator<Item = &PointView> {
    let open = task.closed_at.is_none();
    let points = task.points.iter();
    points.filter(move |p| open && p.state == PointState::ToCheck)
}

/// In the order of `tasks`.
pub fn to_check<'a>(tasks: impl IntoIterator<Item = &'a BoardTask>, now: Timestamp) -> ToCheck {
    let of = |task: &BoardTask| {
        let sight = Sight::new(task, now);
        let rows: Vec<_> = waits(task).map(|p| point_row(&sight, p)).collect();
        (!rows.is_empty()).then(|| TaskToCheck {
            task: task.id.clone(),
            title: task.title.clone(),
            project: linked_text(task),
            count: trn("ui.points.across.points", rows.len()),
            open: tr("ui.points.task.open"),
            rows,
        })
    };
    let tasks: Vec<_> = tasks.into_iter().filter_map(of).collect();
    let count = tasks.iter().map(|task| task.rows.len()).sum();
    ToCheck {
        title: match count {
            0 => tr("ui.since.all_checked"),
            n => trn("ui.glance.points.to_check", n),
        },
        count,
        hint: tr("ui.points.across.hint"),
        all: tr("ui.points.across.all"),
        tasks,
    }
}
