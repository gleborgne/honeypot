//! When the code of a point is kept, and which code the human saw when they found it good.

use honeypot_core::projection::{TaskPoint, TaskRecord};
use honeypot_core::review_guide::points_of;
use honeypot_core::{ItemStatus, PointEdge, TaskId};
use honeypot_engine::marks::edits_since;
use honeypot_workspace::point_marks::trees_of;

use crate::api::review::places_in_order;
use crate::core::Core;

/// The point `item` was just journaled with `status`: its code is kept as it is now. Returns at
/// once.
pub(in crate::api) fn moved(core: &Core, task: &TaskId, item: &str, status: ItemStatus) {
    let board = core.board();
    let points = board.tasks.get(task).map(|record| &record.points);
    let Some(point) = points.and_then(|points| points.iter().find(|p| p.item.is(item))) else {
        return;
    };
    let Some(round) = point.rounds.last() else {
        return;
    };
    let edge = match status {
        ItemStatus::Doing => PointEdge::Start,
        ItemStatus::Done | ItemStatus::Dropped => PointEdge::End,
        // The one that checks the work of another adds nothing to it.
        ItemStatus::Verified
            if (round.answer.as_ref()).is_some_and(|answer| answer.checked_by.is_none()) =>
        {
            PointEdge::End
        }
        ItemStatus::Verified | ItemStatus::Todo => return,
    };
    let Some(worker) = &round.worker else {
        return;
    };
    let number = u32::try_from(point.rounds.len()).unwrap_or(u32::MAX);
    core.engine
        .mark_point(&worker.execution, &worker.agent, point.id, number, edge);
}

/// The revision of the code behind a point the human finds good: `said`, or the code of now when
/// it does not name one. Later reviews tell from it whether the files of the point moved.
pub(super) fn seen(
    core: &Core,
    record: &TaskRecord,
    point: &TaskPoint,
    said: Option<String>,
) -> Option<String> {
    let mut runs = record.executions.iter().map(|e| &e.execution);
    // The run at the top comes first: it is the one the human reviews.
    let run = runs.find(|run| points_of(record, run).iter().any(|p| p.id == point.id))?;
    let places = places_in_order(core, run)?;
    if said
        .as_deref()
        .is_some_and(|said| !trees_of(said, places.len()).is_empty())
    {
        return said;
    }
    match edits_since(&places, &[]) {
        Ok(now) => Some(now.revision),
        Err(e) => {
            tracing::warn!(execution = %run, error = %e, "the code behind an opinion is not known");
            said
        }
    }
}
