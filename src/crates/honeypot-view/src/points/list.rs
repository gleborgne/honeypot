//! The points of one task, by the word that says where they are, in the order the human acts.

use std::collections::HashMap;

use honeypot_client::board::BoardTask;
use honeypot_client::points::{PointsRoute, When};
use honeypot_core::projection::{PointCount, PointState, PointView};
use honeypot_core::{ItemStatus, PointPromise, PrivatePoint, Relocated};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::gestures::{Gesture, Gestures, private_gestures, with_sending};
use super::place::{PlaceWords, place_words};
use super::rounds::{first_words, rounds_of};
use super::words::{
    Picture, agent_of, drop_reason, pictures, private_word, said, some_agent, state_word, title,
    worded,
};
use crate::board::{at_words, full_stop, span_words};
use crate::thread::excerpt;

/// A point of the task, or one only the human sees.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PointKey {
    Shared(u64),
    Private(String),
}

/// What the words of the points are made from.
#[derive(Clone, Copy)]
pub struct Sight<'a> {
    pub task: &'a BoardTask,
    /// The points for the human alone; empty until they are read.
    pub private: &'a [PrivatePoint],
    /// Who would get points now.
    pub route: Option<&'a PointsRoute>,
    /// Where the places are in the files of today, for those the screen looked at.
    pub found: Option<&'a HashMap<PointKey, Relocated>>,
    /// The tasks the screen knows: the name of the one that took a point.
    pub tasks: &'a [BoardTask],
    pub now: Timestamp,
}

impl<'a> Sight<'a> {
    pub fn new(task: &'a BoardTask, now: Timestamp) -> Self {
        Self {
            task,
            private: &[],
            route: None,
            found: None,
            tasks: &[],
            now,
        }
    }

    /// "Moved to “Check the addresses”"; "Moved to another task" when its name is not known.
    pub(super) fn moved(&self, point: &PointView) -> Option<String> {
        let to = point.moved_to.as_ref()?;
        let task = self.tasks.iter().find(|task| &task.id == to);
        Some(match task {
            Some(task) => trf("ui.points.moved.to", &[("task", task.title.clone())]),
            None => tr("ui.points.moved"),
        })
    }

    pub(super) fn relocated(&self, key: &PointKey) -> Option<Relocated> {
        self.found?.get(key).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupKind {
    State(PointState),
    /// "For me", after all the others.
    Private,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointGroup {
    pub kind: GroupKind,
    pub title: String,
    pub count: usize,
    /// Why they are there: "An agent says it is done".
    pub why: String,
    pub rows: Vec<PointRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointRow {
    pub key: PointKey,
    /// `None` for a private point: it gets one the day it is shared.
    pub number: Option<u32>,
    /// "To review", for a reader and for the lists that show no group.
    pub state: String,
    /// Its text on one line.
    pub title: String,
    pub place: Option<PlaceWords>,
    pub pictures: Vec<Picture>,
    /// What is known since: "Dev: Escape closes the menu. Second round."
    pub line: Option<String>,
    /// At the end of the row: "Dev, 6 min".
    pub side: Option<String>,
    /// "Leaves with the next batch"; its button is in the gestures.
    pub leaves: Option<String>,
    /// It has a box: the human may give it to an agent.
    pub tick: Option<String>,
    pub gestures: Gestures,
}

/// "5 handled", folded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedPoints {
    pub title: String,
    /// "4 reviewed, 1 dropped".
    pub detail: String,
    /// In the order of the list.
    pub rows: Vec<PointRow>,
}

/// What the tab says when there is no point at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmptyPoints {
    pub title: String,
    pub what: String,
    /// How to add one without this tab. For the PC only: it names a key.
    pub how: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointList {
    /// "Points".
    pub title: String,
    /// "5 handled out of 11"; `None` when the task has no point of its own.
    pub count: Option<String>,
    /// "Add a point"; `None` when unavailable.
    pub add: Option<String>,
    pub groups: Vec<PointGroup>,
    pub closed: Option<ClosedPoints>,
    pub empty: Option<EmptyPoints>,
}

/// The tooltips of a row: "See the request, the answer and the proof", then "Fold".
pub fn unfold_words(open: bool) -> String {
    tr(match open {
        true => "ui.points.fold",
        false => "ui.points.open",
    })
}

/// The order of the groups. `Good` and `Dropped` are under "handled".
const OPEN: [PointState; 5] = [
    PointState::ToCheck,
    PointState::ToResume,
    PointState::Sent,
    PointState::Doing,
    PointState::Available,
];

pub fn point_list(sight: &Sight<'_>) -> PointList {
    let points = &sight.task.points;
    let groups = groups(sight);
    let nothing = points.is_empty() && sight.private.is_empty();
    PointList {
        title: tr("ui.points.tab"),
        count: (!points.is_empty()).then(|| handled_words(handled(sight.task))),
        add: Some(tr("ui.points.add")),
        groups,
        closed: closed(sight),
        empty: nothing.then(|| EmptyPoints {
            title: tr("ui.points.empty.title"),
            what: tr("ui.points.empty.what"),
            how: tr("ui.points.empty.how"),
        }),
    }
}

/// The groups that hold something, in the order the human acts.
pub fn groups(sight: &Sight<'_>) -> Vec<PointGroup> {
    let shared = OPEN.into_iter().filter_map(|state| {
        let points: Vec<_> = (sight.task.points.iter())
            .filter(|p| p.state == state)
            .collect();
        let count = points.len();
        (count > 0).then(|| PointGroup {
            kind: GroupKind::State(state),
            title: match state {
                PointState::Sent => trn("ui.points.group.sent", count),
                PointState::Available => trn("ui.points.group.available", count),
                state => state_word(state),
            },
            count,
            why: why(sight, state, &points),
            rows: points.into_iter().map(|p| point_row(sight, p)).collect(),
        })
    });
    let count = sight.private.len();
    let private = (count > 0).then(|| PointGroup {
        kind: GroupKind::Private,
        title: private_word(),
        count,
        why: trn("ui.points.why.private", count),
        rows: sight
            .private
            .iter()
            .map(|p| private_row(sight, p))
            .collect(),
    });
    shared.chain(private).collect()
}

fn closed(sight: &Sight<'_>) -> Option<ClosedPoints> {
    let points = sight.task.points.iter().filter(|p| p.state.is_closed());
    let rows: Vec<_> = points.clone().map(|p| point_row(sight, p)).collect();
    let good = points.filter(|p| p.state == PointState::Good).count();
    let parts = [
        ("ui.points.closed.good", good),
        ("ui.points.closed.dropped", rows.len() - good),
    ];
    let parts = parts.into_iter().filter(|(_, n)| *n > 0);
    (!rows.is_empty()).then(|| ClosedPoints {
        title: trn("ui.points.closed.count", rows.len()),
        detail: parts
            .map(|(key, n)| trn(key, n))
            .collect::<Vec<_>>()
            .join(", "),
        rows,
    })
}

/// How many points are handled, and how many there are. Handled is what the human is done with:
/// a point to review still waits for them.
pub fn handled(task: &BoardTask) -> (usize, usize) {
    let done = task.points.iter().filter(|p| p.state.is_closed());
    (done.count(), task.points.len())
}

/// The same from the counts a list of tasks holds.
pub fn handled_in(points: &PointCount) -> (u32, u32) {
    (points.closed, points.total())
}

/// "5 handled out of 11".
pub fn handled_words((done, total): (usize, usize)) -> String {
    trf(
        "ui.thread.items.handled",
        &[("done", done.to_string()), ("total", total.to_string())],
    )
}

/// What the closed section of the points says: what the human has to check first, else how far
/// they are. `true`: it waits for the human.
pub fn drawer_words(task: &BoardTask) -> Option<(String, bool)> {
    let checks = task.points.iter();
    let checks = checks.filter(|p| p.state == PointState::ToCheck).count();
    if checks > 0 {
        return Some((trn("ui.thread.items.to_verify_count", checks), true));
    }
    (!task.points.is_empty()).then(|| (handled_words(handled(task)), false))
}

fn why(sight: &Sight<'_>, state: PointState, points: &[&PointView]) -> String {
    match state {
        PointState::ToCheck => tr("ui.points.why.to_check"),
        PointState::ToResume => tr("ui.points.why.to_resume"),
        PointState::Sent => who_will_read(sight, points),
        PointState::Doing => tr("ui.points.why.doing"),
        PointState::Available => trn("ui.points.why.available", points.len()),
        PointState::Good | PointState::Dropped => String::new(),
    }
}

/// "Dev will read it at the end of its turn", as far as it is known.
fn who_will_read(sight: &Sight<'_>, points: &[&PointView]) -> String {
    let to = |p: &&PointView| p.open_round().and_then(|round| round.agent.clone());
    let first = points.first().and_then(to);
    let same = points.iter().all(|p| to(p) == first);
    let Some(agent) = first.filter(|_| same) else {
        return trn("ui.points.why.sent", points.len());
    };
    let when = sight.route.filter(|route| route.to.agent.agent == agent);
    let key = match when.map(|route| route.when) {
        Some(When::Now) => "ui.points.read.action",
        Some(When::EndOfTurn) => "ui.points.read.turn",
        None => "ui.points.read.later",
    };
    let who = crate::board::agent_label(sight.task, &agent);
    trf(key, &[("n", points.len().to_string()), ("who", who)])
}

/// One point as a row, for any list.
pub fn point_row(sight: &Sight<'_>, point: &PointView) -> PointRow {
    let key = PointKey::Shared(point.id);
    let ticks = point.state.can_leave();
    let found = sight.relocated(&key);
    PointRow {
        number: Some(point.number),
        state: state_word(point.state),
        title: title(&point.text),
        place: (point.place.as_ref()).map(|place| place_words(sight.task, place, found)),
        pictures: pictures(&point.text),
        line: line(sight, point),
        side: side(sight, point),
        leaves: leaves(point),
        tick: ticks.then(|| trf("ui.points.check", &[("n", point.number.to_string())])),
        gestures: with_sending(sight.task, point, sight.route),
        key,
    }
}

pub fn private_row(sight: &Sight<'_>, point: &PrivatePoint) -> PointRow {
    let key = PointKey::Private(point.id.clone());
    let found = sight.relocated(&key);
    PointRow {
        number: None,
        state: private_word(),
        title: title(&point.text),
        place: (point.place.as_ref()).map(|place| place_words(sight.task, place, found)),
        pictures: pictures(&point.text),
        line: None,
        side: None,
        leaves: None,
        tick: None,
        gestures: private_gestures(),
        key,
    }
}

/// "Leaves with the next batch"; nothing once it left.
pub(super) fn leaves(point: &PointView) -> Option<String> {
    let promised = point.promised.filter(|_| point.state.can_leave())?;
    Some(tr(match promised {
        PointPromise::NextBatch => "ui.points.leaves.next",
        PointPromise::Review => "ui.points.leaves.review",
    }))
}

fn side(sight: &Sight<'_>, point: &PointView) -> Option<String> {
    let round = point
        .open_round()
        .filter(|_| point.state == PointState::Doing)?;
    let span = span_words(round.started_at?, sight.now);
    let Some(who) = agent_of(sight.task, round) else {
        return span;
    };
    Some(match span {
        Some(span) => trf("ui.points.doing.since", &[("who", who), ("span", span)]),
        None => who,
    })
}

fn line(sight: &Sight<'_>, point: &PointView) -> Option<String> {
    let task = sight.task;
    let rounds = rounds_of(point);
    let last = rounds.last();
    match point.state {
        PointState::ToCheck => {
            let answer = last.and_then(|round| round.answer.as_ref());
            let who = match answer {
                Some(answer) => super::words::who(task, &answer.by),
                None => some_agent(task, last),
            };
            let text = worded(answer.and_then(|a| a.text.as_deref())).map(first_words);
            let what = text.unwrap_or_else(|| tr("ui.points.no_words"));
            let line = full_stop(&said(who, what));
            Some(match round_words(rounds.len()) {
                Some(round) => format!("{line} {round}"),
                None => line,
            })
        }
        PointState::ToResume => Some(match point.opinion() {
            Some(opinion) => match worded(opinion.note.as_deref()) {
                Some(note) => trf("ui.points.redo.said", &[("text", excerpt(note))]),
                None => tr("ui.points.redo.plain"),
            },
            None => stopped_words(sight, point),
        }),
        PointState::Sent => {
            let round = last?;
            let who = agent_of(task, round)?;
            Some(match round.sent_at {
                Some(at) => {
                    let args = [("who", who), ("when", at_words(at, sight.now))];
                    trf("ui.points.sent_to", &args)
                }
                None => trf("ui.points.sent_to.plain", &[("who", who)]),
            })
        }
        PointState::Doing if last.is_some_and(|round| round.started_at.is_none()) => {
            let who = some_agent(task, last);
            Some(trf("ui.points.received", &[("who", who)]))
        }
        PointState::Dropped => sight.moved(point).or_else(|| {
            drop_reason(point).map(|why| trf("ui.points.dropped.said", &[("text", excerpt(why))]))
        }),
        PointState::Doing | PointState::Available | PointState::Good => None,
    }
}

/// "Dev stopped at 10:24: “I miss the wanted width.”", when it said something before.
pub(super) fn stopped_words(sight: &Sight<'_>, point: &PointView) -> String {
    let rounds = rounds_of(point);
    let who = some_agent(sight.task, rounds.last());
    let since = rounds.last().and_then(|round| round.sent_at);
    let word = point.item.log.iter().rfind(|entry| {
        let agent = matches!(entry.by, honeypot_core::Actor::Agent(_));
        let left = matches!(
            entry.status,
            None | Some(ItemStatus::Todo | ItemStatus::Doing)
        );
        // What it said in an earlier round is another story.
        agent && left && since.is_none_or(|sent| entry.at >= sent)
    });
    let text = word.and_then(|entry| Some((entry.at, worded(entry.text.as_deref())?)));
    match text {
        Some((at, text)) => trf(
            "ui.points.stopped.words",
            &[
                ("who", who),
                ("when", at_words(at, sight.now)),
                ("text", trf("ui.glance.quote", &[("text", excerpt(text))])),
            ],
        ),
        None => trf("ui.points.stopped.plain", &[("who", who)]),
    }
}

/// "Second round."; nothing for the first one.
fn round_words(count: usize) -> Option<String> {
    match count {
        0 | 1 => None,
        2 => Some(tr("ui.points.round.2")),
        3 => Some(tr("ui.points.round.3")),
        n => Some(trn("ui.points.round.many", n)),
    }
}

/// The tooltip of the menu "…" of a row: it names what is in it.
pub fn menu_words(menu: &[Gesture], phone: bool) -> String {
    use super::gestures::PointGesture as G;
    let has = |kind: G| menu.iter().any(|gesture| gesture.kind == kind);
    if !phone && has(G::Send) {
        return tr("ui.points.menu.send");
    }
    let moves = !phone && (has(G::Up) || has(G::Down));
    tr(match (moves, has(G::Delete)) {
        (true, true) => "ui.points.menu",
        (true, false) => "ui.points.menu.move",
        (false, true) => "ui.points.menu.short",
        (false, false) => "ui.points.menu.drop",
    })
}
