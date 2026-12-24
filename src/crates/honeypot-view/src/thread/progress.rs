//! Progress of a task in pieces, and the sentence under its title.

use std::cmp::Ordering;

use honeypot_core::{ItemCounts, PlanStatus, Progress};
use honeypot_i18n::{trf, trn};

use crate::board::{Group, Row};

use super::agents::AgentState;

/// One piece of a progress line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segment {
    Verified,
    Done,
    Asking,
    Doing,
    Todo,
    Dropped,
}

/// More pieces than this do not read as pieces: draw one bar.
const MAX_SEGMENTS: usize = 14;

/// The items of a document, the finished ones first.
pub fn item_segments(counts: &ItemCounts) -> Vec<Segment> {
    [
        (Segment::Verified, counts.verified),
        (Segment::Done, counts.done),
        (Segment::Dropped, counts.dropped),
        (Segment::Doing, counts.doing),
        (Segment::Todo, counts.todo),
    ]
    .into_iter()
    .flat_map(|(segment, n)| std::iter::repeat_n(segment, n))
    .collect()
}

/// The progress of a task in pieces; empty when nothing counts it or when there are too many.
/// The piece after the finished ones says whether the task moves or waits for the human.
pub fn task_segments(row: &Row) -> Vec<Segment> {
    let Some(progress) = row
        .task
        .progress
        .as_ref()
        .filter(|p| p.total > 0 && p.total <= MAX_SEGMENTS)
    else {
        return Vec::new();
    };
    let active = match row.group {
        Group::YourTurn => Segment::Asking,
        Group::Moving => Segment::Doing,
        _ => Segment::Todo,
    };
    if progress.steps.len() == progress.total {
        let is = |status| progress.steps.iter().position(|s| s.status == status);
        let first = is(PlanStatus::InProgress).or_else(|| is(PlanStatus::Pending));
        return (progress.steps.iter().enumerate())
            .map(|(n, step)| match step.status {
                PlanStatus::Completed => Segment::Done,
                PlanStatus::InProgress => active,
                PlanStatus::Pending if Some(n) == first => active,
                PlanStatus::Pending => Segment::Todo,
            })
            .collect();
    }
    let done = progress.done.min(progress.total);
    (0..progress.total)
        .map(|n| match n.cmp(&done) {
            Ordering::Less => Segment::Done,
            Ordering::Equal => active,
            Ordering::Greater => Segment::Todo,
        })
        .collect()
}

/// The steps an agent announced; empty when it did not say how many, or once it has finished: its
/// last report is then out of date. No step of a failed agent is shown as moving.
pub fn step_segments(progress: &Progress, state: Option<AgentState>) -> Vec<Segment> {
    if state == Some(AgentState::Done) {
        return Vec::new();
    }
    let total = progress.total.unwrap_or(0) as usize;
    if total == 0 || total > MAX_SEGMENTS {
        return Vec::new();
    }
    let current = progress.current as usize;
    (1..=total)
        .map(|n| {
            if progress
                .steps
                .get(n - 1)
                .is_some_and(|s| s.status == PlanStatus::Completed)
                || n < current
            {
                Segment::Done
            } else if n == current {
                match state {
                    Some(AgentState::Asks) => Segment::Asking,
                    Some(AgentState::Failed) => Segment::Todo,
                    _ => Segment::Doing,
                }
            } else {
                Segment::Todo
            }
        })
        .collect()
}

/// "4 done out of 7, one question for you": what the pieces mean, under the title of a task.
pub fn task_summary(row: &Row) -> String {
    let mut parts = Vec::new();
    if let Some(p) = row.task.progress.as_ref().filter(|p| p.total > 0) {
        parts.push(match &p.current {
            Some(step) => step.clone(),
            None => trf(
                "ui.thread.done_of",
                &[("done", p.done.to_string()), ("total", p.total.to_string())],
            ),
        });
    }
    let asked = usize::from(row.decision.is_some()) + row.more;
    if asked > 0 {
        parts.push(trn("ui.thread.asks_you", asked));
    }
    parts.join(", ")
}
