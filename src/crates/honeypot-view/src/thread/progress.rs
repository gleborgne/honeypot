//! Progress of a document or of an agent, in pieces.

use honeypot_core::{ItemCounts, PlanStatus, Progress};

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

/// The steps an agent announced; empty when it did not say how many, or once it has finished: its
/// last report is then out of date. No step of a failed agent is shown as moving.
pub fn step_segments(progress: &Progress, state: Option<AgentState>) -> Vec<Segment> {
    if progress.finished || state == Some(AgentState::Done) {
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
                    Some(AgentState::Failed | AgentState::Cut) => Segment::Todo,
                    _ => Segment::Doing,
                }
            } else {
                Segment::Todo
            }
        })
        .collect()
}
