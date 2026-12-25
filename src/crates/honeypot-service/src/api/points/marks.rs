//! When the code of a point is kept, and which code the human saw when they found it good.

use std::time::Duration;

use honeypot_core::projection::{TaskPoint, TaskRecord};
use honeypot_core::review_guide::points_of;
use honeypot_core::{ItemStatus, PointEdge, TaskId};
use honeypot_engine::marks::Place;
use honeypot_git::{GitError, Repo};
use honeypot_workspace::point_marks::trees_of;

use crate::api::review::issued::knows_revision;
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

/// The revision of the code behind a point the human finds good. Later reviews tell from it
/// whether the files of the point moved.
pub(super) enum Seen {
    /// Named by the client among those this service showed, or not to be known.
    Known(Option<String>),
    /// The folders have to be read, which takes as long as Git wants: not with the gate of the
    /// task.
    Read(CodeNow),
}

/// The folders of the run a point belongs to.
pub(super) struct CodeNow {
    places: Vec<Place>,
    /// A revision the client named and this service does not remember.
    said: Option<String>,
}

/// How long Git may take to say what the human has before them.
const GIT_LIMIT: Duration = Duration::from_secs(10);

pub(super) fn seen(
    core: &Core,
    task: &TaskId,
    record: &TaskRecord,
    point: &TaskPoint,
    said: Option<String>,
) -> Seen {
    let mut runs = record.executions.iter().map(|e| &e.execution);
    // The run at the top comes first: it is the one the human reviews.
    let run = runs.find(|run| points_of(record, run).iter().any(|p| p.id == point.id));
    let Some(places) = run.and_then(|run| places_in_order(core, run)) else {
        return Seen::Known(None);
    };
    let said = said.filter(|said| !trees_of(said, places.len()).is_empty());
    match said {
        Some(said) if knows_revision(core, task, record, &said) => Seen::Known(Some(said)),
        said => Seen::Read(CodeNow { places, said }),
    }
}

impl CodeNow {
    /// The code as it is now. `None` when it cannot be read in time, or when the human had
    /// something else before them: their opinion says nothing of the code then.
    pub fn read(self) -> Option<String> {
        let now = self
            .revision()
            .inspect_err(|e| tracing::warn!(error = %e, "the code behind an opinion is not known"))
            .ok()?;
        let count = self.places.len();
        let same = |said: &String| trees_of(said, count) == trees_of(&now, count);
        self.said.as_ref().is_none_or(same).then_some(now)
    }

    /// Written as the engine writes it at a gate.
    fn revision(&self) -> Result<String, GitError> {
        let repos = self.places.iter().map(|place| {
            let git = Repo::open(&place.workdir)?.within(GIT_LIMIT);
            let (tree, head) = (git.working_tree_id()?, git.head()?);
            Ok(format!("{tree}.{}", head.as_deref().unwrap_or("none")))
        });
        Ok(repos.collect::<Result<Vec<_>, GitError>>()?.join("+"))
    }
}
