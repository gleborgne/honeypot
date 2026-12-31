//! The steps of a task as small squares, one each, with what a tooltip says of it; and whether the
//! head of the task is yellow, blue or quiet.

use honeypot_client::board::BoardTask;
use honeypot_client::description::without_images;
use honeypot_core::projection::{PlanKind, PointState, PointView};
use honeypot_core::{ExecutionStatus, PlanStatus};
use honeypot_i18n::{tr, trf};

use super::{Group, Measure, Row, Segment, at_work};
use crate::thread::excerpt;

/// Most characters of a text in the card of a step.
const TOLD: usize = 280;

/// Who the task waits for, as the colour behind its title says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadTone {
    /// Yellow: it waits for the human.
    Yours,
    /// Blue: it goes on without them.
    Going,
    /// Waiting for something else, finished, put aside, closed.
    Quiet,
}

pub fn head_tone(row: &Row) -> HeadTone {
    match row.group {
        Group::YourTurn => HeadTone::Yours,
        Group::Moving => HeadTone::Going,
        _ => HeadTone::Quiet,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Done,
    /// Done by an agent, not checked by the human yet.
    ToCheck,
    Doing,
    /// In progress, and it waits for the human.
    Asks,
    Failed,
    Todo,
    /// To do, and added on the way.
    Added,
}

impl StepState {
    /// The look of its square. Over, a task has nothing more to do about a step that was done: it
    /// is as full as the others. Its card still says that nobody checked it.
    pub fn drawn_in(self, group: Group) -> Self {
        match (self, group) {
            (Self::ToCheck, Group::Finished | Group::Closed) => Self::Done,
            (state, _) => state,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepSquare {
    pub state: StepState,
    /// "Step 3 of 7, in progress", then the title of the step and what is being done, when known.
    pub tip: Vec<String>,
    /// What the card of the step tells under its title.
    pub detail: StepDetail,
}

/// More than the title of a step, as far as it is known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepDetail {
    /// What the human asked for, when the title does not say it all.
    pub asked: Option<String>,
    /// What an agent does about it now.
    pub now: Option<String>,
    /// What came out of it: the result of the step, the last thing said about the point.
    pub result: Option<String>,
}

/// An agent's own steps can differ from the plan shown in the task heading.
pub fn agent_squares(
    progress: &honeypot_core::Progress,
    agent: Option<crate::thread::AgentState>,
) -> Vec<StepSquare> {
    use crate::thread::{AgentState, Segment, step_segments};
    let segments = step_segments(progress, agent);
    let total = segments.len();
    segments
        .into_iter()
        .enumerate()
        .map(|(ix, segment)| {
            let current = ix + 1 == progress.current as usize;
            let state = match segment {
                Segment::Done | Segment::Verified => StepState::Done,
                Segment::Asking => StepState::Asks,
                Segment::Doing => StepState::Doing,
                _ if current && agent == Some(AgentState::Failed) => StepState::Failed,
                _ => StepState::Todo,
            };
            let step = progress.steps.get(ix);
            let title = step.and_then(|s| told(&s.title));
            let now = progress
                .step
                .as_deref()
                .filter(|_| current && state != StepState::Done)
                .and_then(told)
                .filter(|text| Some(text) != title.as_ref());
            let head = trf(
                "ui.glance.square.step",
                &[
                    ("n", (ix + 1).to_string()),
                    ("total", total.to_string()),
                    (
                        "state",
                        state_word(state, agent != Some(AgentState::Working)),
                    ),
                ],
            );
            StepSquare {
                state,
                tip: std::iter::once(head)
                    .chain(title)
                    .chain(now.clone())
                    .collect(),
                detail: StepDetail {
                    asked: None,
                    now: now.filter(|_| step.is_some_and(|s| !s.title.trim().is_empty())),
                    result: step.and_then(|s| s.result.as_deref()).and_then(told),
                },
            }
        })
        .collect()
}

/// One for each step of `measure`, in order. The titles are known only when the task lists the
/// very steps that are counted.
pub fn squares(row: &Row, measure: &Measure) -> Vec<StepSquare> {
    let task = &row.task;
    let fixes = match measure.fixes {
        Some(_) => super::measure::fixes_asked(row),
        None => 0,
    };
    let total = measure.segments.len() - fixes;
    let listed = task.progress.as_ref().map(|progress| &progress.steps);
    let listed = listed.filter(|steps| steps.len() == total);
    let mut states: Vec<StepState> = measure.segments.iter().map(|s| of(*s)).collect();
    if let Some(steps) = listed {
        for (state, step) in states.iter_mut().zip(steps) {
            *state = match step.status {
                PlanStatus::Completed => StepState::Done,
                PlanStatus::InProgress => StepState::Doing,
                // Known to be added, or not: the count says it.
                PlanStatus::Pending if *state == StepState::Added => StepState::Added,
                PlanStatus::Pending => StepState::Todo,
            };
        }
    }
    let running = states.iter().filter(|s| **s == StepState::Doing).count();
    let stuck = if task.status == Some(ExecutionStatus::Failed) && row.group != Group::Moving {
        Some(StepState::Failed)
    } else if running == 1 && row.decision.is_some() {
        // With several in progress, nothing says which one asks.
        Some(StepState::Asks)
    } else {
        None
    };
    if let Some(stuck) = stuck {
        for state in states.iter_mut().filter(|s| **s == StepState::Doing) {
            *state = stuck;
        }
    }
    let idle = at_work(task) == 0;
    let doing = (running == 1 && at_work(task) == 1)
        .then(|| doing_text(task))
        .flatten();
    let key = match counts_points(task) {
        true => "ui.glance.square.point",
        false => "ui.glance.square.step",
    };
    let points = listed.is_none().then(|| points_in_order(task, total));
    let points = points.flatten();
    let square = |(ix, state): (usize, StepState)| {
        if ix >= total {
            let tip = vec![tr("ui.glance.square.fix")];
            let detail = StepDetail::default();
            return StepSquare { state, tip, detail };
        }
        if let Some(points) = &points {
            let now = doing.clone().filter(|_| state == StepState::Doing);
            return of_point(points[ix], state, state_word(state, idle), now);
        }
        let head = trf(
            key,
            &[
                ("n", (ix + 1).to_string()),
                ("total", total.to_string()),
                ("state", state_word(state, idle)),
            ],
        );
        let title = listed.map(|steps| steps[ix].title.trim().to_owned());
        let now = doing.clone().filter(|_| state == StepState::Doing);
        let now = now.filter(|now| title.as_ref() != Some(now));
        let result = listed.and_then(|steps| told(steps[ix].result.as_deref()?));
        let detail = StepDetail {
            asked: None,
            now: now.clone(),
            result,
        };
        let more = title.into_iter().chain(now);
        let tip = std::iter::once(head).chain(more.filter(|line| !line.is_empty()));
        StepSquare {
            state,
            tip: tip.collect(),
            detail,
        }
    };
    states.into_iter().enumerate().map(square).collect()
}

/// The points of the human in the order of the squares: done, to check, in progress, then the others.
/// `None` when the squares count something else.
fn points_in_order(task: &BoardTask, total: usize) -> Option<Vec<&PointView>> {
    let planned = task.glance.plans.iter().any(|plan| plan.total > 0);
    if planned || task.points.len() != total {
        return None;
    }
    let mut points: Vec<&PointView> = task.points.iter().collect();
    points.sort_by_key(|point| {
        let place = match point.state {
            state if state.is_closed() => 0,
            PointState::ToCheck => 1,
            PointState::Doing => 2,
            _ => 3,
        };
        (place, point.number)
    });
    Some(points)
}

fn of_point(point: &PointView, state: StepState, word: String, now: Option<String>) -> StepSquare {
    let word = match state {
        StepState::Asks | StepState::Failed => word,
        // "To check" and "dropped" say more than "to do" and "done".
        _ => crate::points::state_word(point.state),
    };
    let number = point.number.to_string();
    let head = trf(
        "ui.glance.square.named",
        &[("n", number), ("state", word.to_lowercase())],
    );
    let title = excerpt(&point.item.title);
    let asked = told(&without_images(&point.text)).filter(|asked| *asked != title);
    let last = point.item.log.iter().rev();
    let result = last.filter_map(|entry| entry.text.as_deref()).next();
    let tip = [head, title];
    StepSquare {
        state,
        tip: tip.into_iter().filter(|line| !line.is_empty()).collect(),
        detail: StepDetail {
            asked,
            now,
            result: result.and_then(told),
        },
    }
}

/// The start of a text, short enough for a card. `None`: it says nothing.
fn told(text: &str) -> Option<String> {
    let text = excerpt(text);
    let short: String = text.chars().take(TOLD).collect();
    match short.len() < text.len() {
        true => Some(format!("{}…", short.trim_end())),
        false => Some(text).filter(|text| !text.is_empty()),
    }
}

fn of(segment: Segment) -> StepState {
    match segment {
        Segment::Done => StepState::Done,
        Segment::ToCheck => StepState::ToCheck,
        Segment::Doing => StepState::Doing,
        Segment::Todo => StepState::Todo,
        Segment::Added => StepState::Added,
    }
}

fn state_word(state: StepState, idle: bool) -> String {
    tr(match state {
        StepState::Done => "ui.glance.square.done",
        StepState::ToCheck => "ui.glance.square.to_check",
        StepState::Doing if idle => "ui.glance.square.started",
        StepState::Doing => "ui.glance.square.doing",
        StepState::Asks => "ui.glance.square.asks",
        StepState::Failed => "ui.glance.square.failed",
        StepState::Todo => "ui.glance.square.todo",
        StepState::Added => "ui.glance.square.added",
    })
}

/// An audit and a report list points, and so does a task without a plan.
fn counts_points(task: &BoardTask) -> bool {
    match task.glance.plans.iter().find(|plan| plan.total > 0) {
        Some(plan) => matches!(plan.kind, PlanKind::Audit | PlanKind::Report),
        None => task.glance.points.total() > 0,
    }
}

/// What the only agent at work does now.
fn doing_text(task: &BoardTask) -> Option<String> {
    let text = task.doing.as_ref()?.text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}
