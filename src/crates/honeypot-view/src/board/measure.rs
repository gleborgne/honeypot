//! How far a task is: counted steps, never a percentage, never the sum of several plans.

use honeypot_client::board::BoardTask;
use honeypot_client::{DecisionBody, VerdictKind};
use honeypot_core::KanbanColumn;
use honeypot_core::projection::{PlanCount, PlanKind, TaskGlance};
use honeypot_i18n::{tr, trf, trn};

use super::scene::agent_name;
use super::sentence::Mood;
use super::{Group, Row, is_held_by_you};

/// More steps than this do not each get a piece that can be seen.
const MOST_PIECES: usize = 24;

/// One part of the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segment {
    Done,
    /// An agent did it, the human did not check it yet.
    ToCheck,
    Doing,
    Todo,
    /// To do, and added on the way: dotted.
    Added,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measure {
    /// One for each step, in order.
    pub segments: Vec<Segment>,
    /// "2 of 6 done", "Audit: 4 of 9 handled", "Screen: 1 of 5 done".
    pub words: String,
    /// The same for a list: "Audit: 4 of 9".
    pub short: String,
    /// "+3 steps": the plan grew.
    pub added: Option<String>,
    /// "+2 fixes", also at the end of `added`: the reviewer asks for them.
    pub fixes: Option<String>,
    /// The other plans, in words only: "Service: 2 of 6 done".
    pub others: Vec<String>,
    /// `Yours`: amber; `Good`: green, the task is over; else the colour of the work.
    pub mood: Mood,
}

impl Measure {
    /// "3 of 9 done, +3 steps": in one line, for the phone.
    pub fn line(&self) -> String {
        match &self.added {
            Some(added) => format!("{}, {added}", self.words),
            None => self.words.clone(),
        }
    }

    /// The part of the steps that is done, checked or not, 0 to 1: what a ring draws.
    pub fn part_done(&self) -> f32 {
        let done = |s: &&Segment| matches!(s, Segment::Done | Segment::ToCheck);
        let done = self.segments.iter().filter(done);
        done.count() as f32 / self.segments.len().max(1) as f32
    }

    /// What the bar draws: a piece and how many steps it stands for. Each step has its own
    /// piece, up to [`MOST_PIECES`]; past that, neighbours that look the same are one long piece.
    pub fn pieces(&self) -> Vec<(Segment, usize)> {
        if self.segments.len() <= MOST_PIECES {
            return self.segments.iter().map(|segment| (*segment, 1)).collect();
        }
        let runs = self.segments.chunk_by(|a, b| a == b);
        runs.map(|run| (run[0], run.len())).collect()
    }
}

/// `None`: no plan, no point. No bar then.
pub fn measure(row: &Row) -> Option<Measure> {
    let task = &row.task;
    let glance = &task.glance;
    let plans: Vec<&PlanCount> = glance
        .plans
        .iter()
        .filter(|p| !row.landed && p.total > 0)
        .collect();
    let several = plans.len() > 1;
    // The plan of one agent is not the plan of the task when others work beside it.
    let owned = |plan: &PlanCount| plan.kind == PlanKind::Agent && glance.agents.len() > 1;
    let mut measure = if let Some(first) = plans.first() {
        Measure {
            segments: segments(first),
            words: plan_words(first, several || owned(first), false),
            short: plan_words(first, several || owned(first), true),
            added: added_words(first),
            fixes: None,
            others: plans[1..]
                .iter()
                .map(|plan| plan_words(plan, true, false))
                .collect(),
            mood: Mood::Plain,
        }
    } else if glance.points.total() > 0 {
        let points = &glance.points;
        let (done, total) = crate::points::handled_in(points);
        let words = match points.to_check {
            0 => count_words("ui.glance.measure.points", done, total),
            _ => check_words(task),
        };
        let mut measure = plain(done, points.doing, total, words);
        measure.segments = bar(done, points.to_check, points.doing, total, 0);
        measure
    } else {
        // An older service counts, and says nothing more.
        let known = *glance == TaskGlance::default();
        let progress = task.progress.as_ref().filter(|p| known && p.total > 0)?;
        let number = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        let (done, total) = (number(progress.done), number(progress.total));
        let doing = u32::from(progress.current.is_some() && done < total);
        plain(done, doing, total, done_words(done, total))
    };
    let fixes = fixes_asked(row);
    if fixes > 0 {
        // "5 of 5 done" alone would say that nothing is left.
        let words = trn("ui.glance.measure.fixes", fixes);
        let more = std::iter::repeat_n(Segment::Added, fixes);
        measure.segments.extend(more);
        measure.short = format!("{}, {words}", measure.short);
        measure.fixes = Some(words.clone());
        measure.added = Some(match measure.added.take() {
            Some(added) => format!("{added}, {words}"),
            None => words,
        });
    }
    let finished =
        task.column == KanbanColumn::Done || (row.is_over() && row.group != Group::Closed);
    measure.mood = if finished && task.column != KanbanColumn::Cancelled {
        Mood::Good
    } else if row.group == Group::YourTurn && (row.decision.is_none() || is_held_by_you(row)) {
        Mood::Yours
    } else {
        Mood::Plain
    };
    Some(measure)
}

/// How many fixes the reviewer asks for, in the review that waits for the human.
pub(super) fn fixes_asked(row: &Row) -> usize {
    match row.decision.as_ref().map(|decision| &decision.body) {
        Some(DecisionBody::DiffReview {
            verdict: Some(verdict),
            ..
        }) if verdict.kind != VerdictKind::Approved => verdict.points.len().max(1),
        _ => 0,
    }
}

fn plain(done: u32, doing: u32, total: u32, words: String) -> Measure {
    Measure {
        segments: bar(done, 0, doing, total, 0),
        short: words.clone(),
        words,
        added: None,
        fixes: None,
        others: Vec::new(),
        mood: Mood::Plain,
    }
}

fn segments(plan: &PlanCount) -> Vec<Segment> {
    bar(plan.done, 0, plan.doing, plan.total, plan.added)
}

/// The added steps are at the end of the bar: only those still to do are dotted.
fn bar(done: u32, to_check: u32, doing: u32, total: u32, added: u32) -> Vec<Segment> {
    let done = done.min(total);
    let checked = (done + to_check).min(total);
    let started = (checked + doing).min(total);
    let old = total - added.min(total);
    (0..total)
        .map(|ix| match ix {
            ix if ix < done => Segment::Done,
            ix if ix < checked => Segment::ToCheck,
            ix if ix < started => Segment::Doing,
            ix if ix < old => Segment::Todo,
            _ => Segment::Added,
        })
        .collect()
}

/// "6 points to review, 1 not sent": what the agents did shows, even when the human
/// did not check anything yet. Short, for the title is beside it: the squares show the others.
fn check_words(task: &BoardTask) -> String {
    let points = &task.glance.points;
    // The counts do not tell those never sent from those an agent has not read yet.
    let kept = u32::try_from(crate::points::pending(task)).unwrap_or(u32::MAX);
    let left = match kept >= points.todo {
        true => "unsent",
        false => "todo",
    };
    let parts = [
        ("to_check", points.to_check),
        ("doing", points.doing),
        (left, points.todo),
    ];
    let said = parts.into_iter().filter(|(_, n)| *n > 0);
    let said = said.map(|(part, n)| trn(&format!("ui.glance.measure.check.{part}"), n));
    said.collect::<Vec<_>>().join(", ")
}

/// "1 done of 5".
pub(crate) fn done_words(done: u32, total: u32) -> String {
    count_words("ui.glance.measure.steps", done, total)
}

/// `key` holds the sentence, and `{key}.done` its first half: French gives "2 faits sur 6",
/// where only the number of those done decides the plural.
fn count_words(key: &str, done: u32, total: u32) -> String {
    trf(
        key,
        &[
            ("done", trn(&format!("{key}.done"), done)),
            ("n", done.to_string()),
            ("total", total.to_string()),
        ],
    )
}

/// What a plan is about, in front of its count. The only plan of a task needs no name; an audit
/// always says it is one.
fn plan_name(plan: &PlanCount, several: bool) -> Option<String> {
    match plan.kind {
        PlanKind::Audit => Some(tr("ui.glance.plan.audit")),
        _ if !several => None,
        PlanKind::Plan => Some(tr("ui.glance.plan.plan")),
        PlanKind::Report => Some(tr("ui.glance.plan.report")),
        PlanKind::Recipe => Some(tr("ui.glance.plan.recipe")),
        PlanKind::Agent => {
            let label = plan.owner_label.as_deref();
            let owner = plan.owner.as_deref().unwrap_or_default();
            Some(agent_name(label, owner)).filter(|name| !name.is_empty())
        }
    }
}

fn plan_words(plan: &PlanCount, several: bool, short: bool) -> String {
    let count = match plan.kind {
        PlanKind::Audit | PlanKind::Report if short => trf(
            "ui.glance.measure.short",
            &[
                ("n", plan.done.to_string()),
                ("total", plan.total.to_string()),
            ],
        ),
        PlanKind::Audit | PlanKind::Report => {
            count_words("ui.glance.measure.handled", plan.done, plan.total)
        }
        _ => done_words(plan.done, plan.total),
    };
    match plan_name(plan, several) {
        Some(name) => trf("ui.glance.plan.named", &[("name", name), ("count", count)]),
        None => count,
    }
}

fn added_words(plan: &PlanCount) -> Option<String> {
    let key = match plan.kind {
        PlanKind::Audit | PlanKind::Report => "ui.glance.measure.added_points",
        _ => "ui.glance.measure.added",
    };
    (plan.added > 0).then(|| trn(key, plan.added))
}
