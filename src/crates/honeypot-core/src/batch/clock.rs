//! When things happened, as the batches read it: what is written later is later, even when the
//! clock of the machine was set back, and what the logbook counted stays counted.

use std::collections::BTreeMap;

use jiff::{SignedDuration, Timestamp};

use super::Family;
use crate::{Actor, EventEnvelope, ExecutionEvent, ExecutionId, TaskEvent};

/// How far the logbook counted the runs of a family.
#[derive(Clone, Copy)]
pub(super) struct Counted<'a> {
    until: Option<Timestamp>,
    /// The last batch says it: its place in the journal of the task, and the last event of each
    /// run. A batch written before it did has only its end.
    upto: Option<(u64, &'a BTreeMap<ExecutionId, u64>)>,
    /// The earliest time among what came after, when the clock was set back below `until`.
    behind: Option<Timestamp>,
}

impl<'a> Counted<'a> {
    /// Up to the batch of the logbook that ended at `until`.
    pub fn until(family: &Family<'a>, until: Option<Timestamp>) -> Self {
        let mut closed = closed(family).filter(|(_, ended, _)| Some(*ended) == until);
        let mut counted = Self {
            until,
            upto: closed
                .next()
                .and_then(|(seq, _, upto)| (!upto.is_empty()).then_some((seq, upto))),
            behind: None,
        };
        let runs = family.runs.iter().flat_map(|(run, events)| {
            let new = move |e: &&EventEnvelope<_>| counted.is_new_in(run, e.seq);
            events.iter().filter(new).map(|e| e.ts)
        });
        let task = family.task.iter().filter(|e| counted.is_new(e.seq));
        let task = task.filter(|e| is_of_an_agent(e)).map(|e| e.ts);
        let earliest = runs.chain(task).min();
        counted.behind = earliest.filter(|at| until.is_some_and(|until| *at <= until));
        counted
    }

    /// The clock was set back since the last batch.
    pub fn is_behind(&self) -> bool {
        self.behind.is_some()
    }

    /// The logbook did not count this event of the task.
    fn is_new(&self, seq: u64) -> bool {
        self.upto.is_some_and(|(closed, _)| seq > closed)
    }

    /// The logbook did not count this event of `run`.
    fn is_new_in(&self, run: &ExecutionId, seq: u64) -> bool {
        self.upto
            .is_some_and(|(_, upto)| seq > upto.get(run).copied().unwrap_or(0))
    }

    /// The time of what was not counted: after what was, and the same for every journal, so that
    /// what was done together stays together.
    fn after(&self, ts: Timestamp) -> Timestamp {
        let (Some(until), Some(behind)) = (self.until, self.behind) else {
            return ts;
        };
        let moved = |at: Timestamp| {
            let start = just_after(until);
            start
                .checked_add(at.duration_since(behind))
                .unwrap_or(start)
        };
        // Once the clock is right again, its times are.
        if ts <= until {
            moved(ts)
        } else {
            ts.max(moved(until))
        }
    }

    /// Up to the last batch of the logbook.
    pub fn last(family: &Family<'a>) -> Self {
        let last = closed(family).next().map(|(_, ended, _)| ended);
        Self::until(family, last)
    }

    /// The events of a run with their time.
    pub fn run<'e>(
        self,
        run: &'e ExecutionId,
        events: &'e [EventEnvelope<ExecutionEvent>],
    ) -> impl Iterator<Item = (Timestamp, &'e EventEnvelope<ExecutionEvent>)> + use<'a, 'e> {
        let mut clock = Clock::default();
        events.iter().map(move |envelope| {
            let at = match self.is_new_in(run, envelope.seq) {
                true => self.after(envelope.ts),
                false => envelope.ts,
            };
            (clock.read(at), envelope)
        })
    }

    /// What the agents did in the task, with its time.
    pub fn task(
        self,
        events: &'a [EventEnvelope<TaskEvent>],
    ) -> Vec<(Timestamp, &'a EventEnvelope<TaskEvent>)> {
        let mut clock = Clock::default();
        let agents = events.iter().filter(|e| is_of_an_agent(e));
        agents
            .map(|envelope| {
                let at = match self.is_new(envelope.seq) {
                    true => self.after(envelope.ts),
                    false => envelope.ts,
                };
                (clock.read(at), envelope)
            })
            .collect()
    }
}

fn is_of_an_agent(envelope: &EventEnvelope<TaskEvent>) -> bool {
    matches!(
        &envelope.event,
        TaskEvent::DocumentPublished {
            by: Actor::Agent(_),
            ..
        } | TaskEvent::ItemUpdated {
            by: Actor::Agent(_),
            ..
        }
    )
}

/// The batches of the family in the logbook, latest first: their place in the journal of the
/// task, their end and what they counted.
fn closed<'a>(
    family: &Family<'a>,
) -> impl Iterator<Item = (u64, Timestamp, &'a BTreeMap<ExecutionId, u64>)> {
    let runs = family.runs;
    family.task.iter().rev().filter_map(move |e| {
        let TaskEvent::BatchClosed(batch) = &e.event else {
            return None;
        };
        let run = batch.batch.execution();
        let ours = runs.iter().any(|(id, _)| *id == run);
        ours.then_some((e.seq, batch.ended_at, &batch.upto))
    })
}

#[derive(Default)]
struct Clock {
    last: Option<Timestamp>,
}

impl Clock {
    /// `ts`, or just after the event before it when it is earlier.
    fn read(&mut self, ts: Timestamp) -> Timestamp {
        let at = match self.last.filter(|last| ts < *last) {
            Some(last) => just_after(last),
            None => ts,
        };
        self.last = Some(at);
        at
    }
}

pub(super) fn just_after(at: Timestamp) -> Timestamp {
    at.checked_add(SignedDuration::from_nanos(1)).unwrap_or(at)
}
