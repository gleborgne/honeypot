//! "Since your last visit": what is new since the mark, and what still waits for a look. Each
//! count knows its tasks, so that a click keeps them on the Board. The list of tasks has its
//! filters here too: one rule for a count and for what the click shows.

use honeypot_client::DecisionBody;
use honeypot_core::{KanbanColumn, TaskId, Visit};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::scene::{days_before, forgotten_points, is_circles, over_at};
use super::{Board, Group, Row, Scene, at_work, needs_you};
use crate::viewmodel;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    /// Tasks with a new request.
    Decisions,
    /// Tasks finished since the mark.
    Finished,
    /// Documents published since the mark.
    Documents,
    Circles,
    PointsToCheck,
    Forgotten,
    /// The human must answer.
    Yours,
    /// Goes in circles, or waits for something else than the human or its own start hour.
    Blocked,
    /// Anything new.
    New,
}

/// One count of the band. Never 0: an empty one is not in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SinceItem {
    pub filter: Filter,
    pub count: usize,
    /// "3 decisions", "5 points to review".
    pub text: String,
    pub tasks: Vec<TaskId>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Since {
    /// "yesterday, 18:40". `None`: the service keeps no mark, so nothing can be called new.
    pub when: Option<String>,
    /// Decisions, finished tasks, documents.
    pub news: Vec<SinceItem>,
    /// Still to look at, new or not: circles, points to check, forgotten points.
    pub standing: Vec<SinceItem>,
}

impl Since {
    /// There is a mark, and nothing after it.
    pub fn is_quiet(&self) -> bool {
        self.when.is_some() && self.news.is_empty()
    }
}

/// `board`: the tasks the screen shows, with its filter of projects applied.
pub fn since(board: &Board, scene: &Scene<'_>, visit: Option<&Visit>) -> Since {
    let items = |filters: [Filter; 3]| {
        filters
            .into_iter()
            .filter_map(|filter| filter.item(board, scene, visit))
            .collect()
    };
    Since {
        when: visit.map(|visit| mark_words(visit.mark, scene.now)),
        news: items([Filter::Decisions, Filter::Finished, Filter::Documents]),
        standing: items([Filter::Circles, Filter::PointsToCheck, Filter::Forgotten]),
    }
}

/// The card says "New": something of the task came after the mark, and it was not opened since.
pub fn is_new(row: &Row, scene: &Scene<'_>, visit: Option<&Visit>) -> bool {
    Filter::New.count(row, scene, visit) > 0
}

impl Filter {
    /// The filters of the task list, after "All".
    pub const LIST: [Self; 4] = [Self::Yours, Self::Blocked, Self::PointsToCheck, Self::New];

    /// How much of it this task holds: requests, documents, points, or 1 for the task itself.
    pub fn count(self, row: &Row, scene: &Scene<'_>, visit: Option<&Visit>) -> usize {
        // Put aside: it asks for nothing until it comes back.
        if row.group == Group::Snoozed {
            return 0;
        }
        let task = &row.task;
        let new = |at: Timestamp| visit.is_some_and(|visit| visit.is_new(&task.id, at));
        let open = row.group != Group::Closed;
        let asked = scene.inbox.iter().filter(|d| d.task == task.id && open);
        let one = usize::from;
        match self {
            // Tasks, as the title and the cards count them; not the requests inside.
            Self::Decisions => {
                let mut asked = asked;
                one(asked.any(|d| needs_you(d, scene.now) && new(d.asked(scene.now))))
            }
            Self::Finished => {
                let over = row.group == Group::Finished;
                let given_up = task.column == KanbanColumn::Cancelled;
                one(over && !given_up && new(over_at(task)))
            }
            Self::Documents => {
                let dates = task.document_names.iter().filter_map(|d| d.published_at);
                dates.filter(|at| open && new(*at)).count()
            }
            Self::Circles => one(asked.filter(|d| is_circles(d)).count() > 0),
            Self::PointsToCheck if open => task.glance.points.to_check as usize,
            Self::PointsToCheck => 0,
            Self::Forgotten => forgotten_points(row) as usize,
            Self::Yours => one(row.group == Group::YourTurn),
            Self::Blocked => {
                let circles = Self::Circles.count(row, scene, visit) > 0;
                let held = match task.status {
                    Some(_) => at_work(task) == 0,
                    None => task.blocked,
                };
                one(circles || row.group == Group::Waiting && held)
            }
            Self::New => {
                let alerts = asked
                    .filter(|d| matches!(d.body, DecisionBody::StuckAlert { .. }))
                    .any(|d| new(d.asked(scene.now)));
                let facts = [Self::Decisions, Self::Finished, Self::Documents];
                let news = facts.iter().any(|f| f.count(row, scene, visit) > 0);
                let changed = super::resume::baseline(row, visit)
                    .is_some_and(|mark| super::resume::resume(row, Some(mark)).through > mark);
                one(alerts || news || changed)
            }
        }
    }

    /// The task stays when this filter is on.
    pub fn keeps(self, row: &Row, scene: &Scene<'_>, visit: Option<&Visit>) -> bool {
        self.count(row, scene, visit) > 0
    }

    /// Its count over the whole board; `None` when it is empty.
    pub fn item(
        self,
        board: &Board,
        scene: &Scene<'_>,
        visit: Option<&Visit>,
    ) -> Option<SinceItem> {
        let rows = Group::ALL.into_iter().flat_map(|group| board.rows(group));
        let mut count = 0;
        let mut tasks = Vec::new();
        for row in rows {
            let here = self.count(row, scene, visit);
            count += here;
            if here > 0 {
                tasks.push(row.task.id.clone());
            }
        }
        (count > 0).then(|| SinceItem {
            filter: self,
            count,
            text: trn(self.key(), count),
            tasks,
        })
    }

    /// The Board with only what this filter keeps. The drawer "For later" is not part of the
    /// answer and stays whole; a task in it that the filter keeps shows with those that wait.
    pub fn only(self, mut board: Board, scene: &Scene<'_>, visit: Option<&Visit>) -> Board {
        let kept = |row: &Row| self.keeps(row, scene, visit);
        for rows in [
            &mut board.your_turn,
            &mut board.pinned,
            &mut board.moving,
            &mut board.waiting,
            &mut board.snoozed,
            &mut board.finished,
            &mut board.closed,
        ] {
            rows.retain(kept);
        }
        let set_aside = board.later.iter().filter(|row| kept(row));
        board.waiting.extend(set_aside.cloned());
        board
    }

    fn key(self) -> &'static str {
        match self {
            Self::Decisions => "ui.since.decisions",
            Self::Finished => "ui.since.finished",
            Self::Documents => "ui.since.documents",
            Self::Circles => "ui.since.circles",
            Self::PointsToCheck => "ui.glance.points.to_check",
            Self::Forgotten => "ui.glance.points.forgotten",
            Self::Yours => "ui.since.yours",
            Self::Blocked => "ui.since.blocked",
            Self::New => "ui.since.new",
        }
    }

    /// The name of the filter in the task list.
    pub fn label(self) -> String {
        tr(match self {
            Self::Decisions => "ui.since.filter.decisions",
            Self::Finished => "ui.since.filter.finished",
            Self::Documents => "ui.since.filter.documents",
            Self::Circles => "ui.since.filter.circles",
            Self::PointsToCheck => "ui.since.filter.to_check",
            Self::Forgotten => "ui.since.filter.forgotten",
            Self::Yours => "ui.board.group.your_turn",
            Self::Blocked => "ui.since.filter.blocked",
            Self::New => "ui.since.filter.new",
        })
    }

    /// The title over what the filter keeps: "2 finished tasks since yesterday", "3 blocked
    /// tasks"; without anything left, a sentence that says so.
    pub fn title(self, count: usize, visit: Option<&Visit>, now: Timestamp) -> String {
        if count == 0 {
            return tr(match self {
                Self::Blocked => "ui.since.none.blocked",
                Self::PointsToCheck => "ui.since.none.to_check",
                _ => "ui.board.empty.filtered",
            });
        }
        let key = match self {
            Self::Finished => "ui.since.title.finished",
            Self::Circles => "ui.since.title.circles",
            other => other.key(),
        };
        let what = trn(key, count);
        let news = [Self::Decisions, Self::Finished, Self::Documents, Self::New];
        let Some(visit) = visit.filter(|_| news.contains(&self)) else {
            return what;
        };
        let since = match days_before(visit.mark, now) {
            0 => trf(
                "ui.since.from.today",
                &[("time", viewmodel::local_clock(visit.mark))],
            ),
            1 => tr("ui.since.from.yesterday"),
            _ => tr("ui.since.from.visit"),
        };
        format!("{what} {since}")
    }
}

/// "10:41" today, "yesterday, 18:40", then the date.
pub(super) fn mark_words(mark: Timestamp, now: Timestamp) -> String {
    match days_before(mark, now) {
        0 => viewmodel::local_clock(mark),
        1 => trf(
            "ui.since.yesterday",
            &[("time", viewmodel::local_clock(mark))],
        ),
        _ => viewmodel::relative_when(mark, now, &jiff::tz::TimeZone::system()),
    }
}
