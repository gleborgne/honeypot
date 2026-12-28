//! The steps of a task as small squares, one each, with what a tooltip says of it; and whether the
//! head of the task is yellow, blue or quiet.

use honeypot_client::board::BoardTask;
use honeypot_core::projection::PlanKind;
use honeypot_core::{ExecutionStatus, PlanStatus};
use honeypot_i18n::{tr, trf};

use super::{Group, Measure, Row, Segment, at_work};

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
    Doing,
    /// In progress, and it waits for the human.
    Asks,
    Failed,
    Todo,
    /// To do, and added on the way.
    Added,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepSquare {
    pub state: StepState,
    /// "Step 3 of 7, in progress", then the title of the step and what is being done, when known.
    pub tip: Vec<String>,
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
    let square = |(ix, state): (usize, StepState)| {
        if ix >= total {
            let tip = vec![tr("ui.glance.square.fix")];
            return StepSquare { state, tip };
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
        let more = title.clone().into_iter();
        let more = more.chain(now.filter(|now| title.as_ref() != Some(now)));
        let tip = std::iter::once(head).chain(more.filter(|line| !line.is_empty()));
        StepSquare {
            state,
            tip: tip.collect(),
        }
    };
    states.into_iter().enumerate().map(square).collect()
}

fn of(segment: Segment) -> StepState {
    match segment {
        Segment::Done => StepState::Done,
        Segment::Doing => StepState::Doing,
        Segment::Todo => StepState::Todo,
        Segment::Added => StepState::Added,
    }
}

fn state_word(state: StepState, idle: bool) -> String {
    tr(match state {
        StepState::Done => "ui.glance.square.done",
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
