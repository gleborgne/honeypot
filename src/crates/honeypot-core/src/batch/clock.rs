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
}

impl<'a> Counted<'a> {
    /// Up to the batch of the logbook that ended at `until`.
    pub fn until(family: &Family<'a>, until: Option<Timestamp>) -> Self {
        let mut closed = closed(family).filter(|(_, ended, _)| Some(*ended) == until);
        Self {
            until,
            upto: closed
                .next()
                .and_then(|(seq, _, upto)| (!upto.is_empty()).then_some((seq, upto))),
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
        let counted = self
            .upto
            .map(|(_, upto)| upto.get(run).copied().unwrap_or(0));
        let mut clock = Clock::default();
        events.iter().map(move |envelope| {
            let new = counted.is_some_and(|counted| envelope.seq > counted);
            let floor = self.until.filter(|_| new);
            (clock.read(envelope.ts, floor), envelope)
        })
    }

    /// What the agents did in the task, with its time.
    pub fn task(
        self,
        events: &'a [EventEnvelope<TaskEvent>],
    ) -> Vec<(Timestamp, &'a EventEnvelope<TaskEvent>)> {
        let mut clock = Clock::default();
        let agents = events.iter().filter(|e| {
            matches!(
                &e.event,
                TaskEvent::DocumentPublished {
                    by: Actor::Agent(_),
                    ..
                } | TaskEvent::ItemUpdated {
                    by: Actor::Agent(_),
                    ..
                }
            )
        });
        agents
            .map(|envelope| {
                let new = self.upto.is_some_and(|(closed, _)| envelope.seq > closed);
                let floor = self.until.filter(|_| new);
                (clock.read(envelope.ts, floor), envelope)
            })
            .collect()
    }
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
    /// `ts`, or just after the event before it and after `floor` when it is earlier than them.
    fn read(&mut self, ts: Timestamp, floor: Option<Timestamp>) -> Timestamp {
        let mut at = ts;
        if let Some(last) = self.last.filter(|last| at < *last) {
            at = just_after(last);
        }
        if let Some(floor) = floor.filter(|floor| at <= *floor) {
            at = just_after(floor);
        }
        self.last = Some(at);
        at
    }
}

fn just_after(at: Timestamp) -> Timestamp {
    at.checked_add(SignedDuration::from_nanos(1)).unwrap_or(at)
}
