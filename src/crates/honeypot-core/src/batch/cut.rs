//! Where the batches of a run begin and end, read from its journal and from those of the runs its
//! agents started. The same journals always give the same batches.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{SignedDuration, Timestamp};

use super::clock::{Counted, just_after};
use super::facts::{Span, facts};
use super::{BatchId, BatchOutcome, LAST_WORDS_CHARS, MAX_ASKED, Quote, cut_text};
use crate::event::BatchClosed;
use crate::projection::{PendingKind, Projection, TaskRecord, before_points, holds_point};
use crate::{
    Actor, AgentRunStatus, EventEnvelope, ExecutionEvent, ExecutionId, ExecutionState,
    ExecutionStatus, HumanAnswer, HumanRequestKind, PointsTo, TaskEvent,
};

/// A run of the human, with the runs its agents started below it.
pub struct Family<'a> {
    pub record: &'a TaskRecord,
    /// The journal of the task.
    pub task: &'a [EventEnvelope<TaskEvent>],
    /// The run of the human first.
    pub runs: &'a [(ExecutionId, Vec<EventEnvelope<ExecutionEvent>>)],
    /// Longest request in the batches, in characters: [`super::ASKED_CHARS`] for the logbook.
    pub asked_chars: usize,
}

/// Nobody works in these runs and nothing will move alone: a batch may be over.
pub fn at_rest<'a>(runs: impl IntoIterator<Item = &'a ExecutionState>) -> bool {
    runs.into_iter().all(|state| work_of(state) == Work::Quiet)
}

/// The batches that ended after `after`, oldest first; those that changed nothing are there too
/// ([`super::BatchFacts::is_empty`]). Their `number` is 0: the logbook gives it.
///
/// `group`: work that goes on again within this time belongs to the same batch. `after`: the end
/// of the last batch already in the logbook, never to be counted again. The caller waited for
/// `group` without an event: a batch at rest at the end of the journals is over.
pub fn cut(family: &Family, group: SignedDuration, after: Option<Timestamp>) -> Vec<BatchClosed> {
    let Some((main, _)) = family.runs.first() else {
        return Vec::new();
    };
    let counted = Counted::until(family, after);
    let mut cutter = Cutter {
        family,
        main,
        after,
        behind: counted.is_behind(),
        task: counted.task(family.task),
        upto: BTreeMap::new(),
        runs: BTreeMap::new(),
        open: None,
        asked: Vec::new(),
        out: Vec::new(),
    };
    let mut last: Option<Timestamp> = None;
    for (at, run, envelope) in in_order(family.runs, counted) {
        if let Some(last) = last {
            let counted = after.is_some_and(|after| last <= after && at > after);
            if counted || at.duration_since(last) >= group {
                cutter.pause(last, counted, last);
            }
        }
        cutter.apply(at, run, envelope);
        last = Some(at);
    }
    if let Some(last) = last {
        // No run did anything since: what the agents did in the task is of this batch, even when
        // a clock set back meanwhile tells the journals apart.
        let task = cutter.task.last().map_or(last, |(at, _)| last.max(*at));
        cutter.pause(last, false, task);
    }
    cutter.out
}

type Entry<'a> = (
    Timestamp,
    &'a ExecutionId,
    &'a EventEnvelope<ExecutionEvent>,
);

/// Every event by time. A clock set back never changes the order inside a journal, nor puts back
/// new work among what is counted.
fn in_order<'a>(
    runs: &'a [(ExecutionId, Vec<EventEnvelope<ExecutionEvent>>)],
    counted: Counted,
) -> Vec<Entry<'a>> {
    let mut all: Vec<Entry> = Vec::new();
    for (run, events) in runs {
        let events = counted.run(run, events);
        all.extend(events.map(|(at, envelope)| (at, run, envelope)));
    }
    all.sort_by_key(|(at, ..)| *at);
    all
}

/// What the agents do, together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Work {
    /// Nobody works and nothing will move alone.
    Quiet,
    /// Everybody waits for an answer of the human: the batch goes on with it.
    Held,
    Works,
}

/// A request of the human. `message`: its id in the run, while it can still change.
#[derive(Debug, Clone)]
struct Asked {
    message: Option<String>,
    text: String,
}

struct Open {
    id: BatchId,
    from: Timestamp,
    agents: Vec<(ExecutionId, String)>,
    said: Option<Quote>,
}

struct Cutter<'a> {
    family: &'a Family<'a>,
    main: &'a ExecutionId,
    after: Option<Timestamp>,
    /// The clock was set back since then.
    behind: bool,
    /// What the agents did in the task.
    task: Vec<(Timestamp, &'a EventEnvelope<TaskEvent>)>,
    /// The last event read of each run.
    upto: BTreeMap<ExecutionId, u64>,
    runs: BTreeMap<ExecutionId, ExecutionState>,
    open: Option<Open>,
    /// Those of the open batch, else of the last one.
    asked: Vec<Asked>,
    out: Vec<BatchClosed>,
}

impl Cutter<'_> {
    fn apply(
        &mut self,
        at: Timestamp,
        run: &ExecutionId,
        envelope: &EventEnvelope<ExecutionEvent>,
    ) {
        let state = self.runs.entry(run.clone()).or_default();
        if at == envelope.ts {
            state.apply(envelope);
        } else {
            state.apply(&EventEnvelope {
                ts: at,
                ..envelope.clone()
            });
        }
        self.upto.insert(run.clone(), envelope.seq);
        let words = self.words(run, envelope);
        let begins = words.is_some();
        if self.open.is_none() && (begins || self.work() == Work::Works) {
            if begins {
                self.asked.clear();
            }
            self.open = Some(Open {
                id: BatchId::new(run, envelope.seq),
                from: at,
                agents: Vec::new(),
                said: None,
            });
        }
        self.asked.extend(words.into_iter().flatten());
        self.follow(run, envelope);
    }

    /// The request of the human in this event, if it is one.
    fn words(
        &mut self,
        run: &ExecutionId,
        envelope: &EventEnvelope<ExecutionEvent>,
    ) -> Option<Vec<Asked>> {
        let said = |text: &str| {
            vec![Asked {
                message: None,
                text: text.to_owned(),
            }]
        };
        match &envelope.event {
            ExecutionEvent::Started { .. } if run == self.main => Some(self.launch()),
            ExecutionEvent::HumanMessage {
                id,
                text,
                by: Actor::Human | Actor::Concierge,
                ..
            } => Some(self.asked_by(id, text)),
            ExecutionEvent::HumanAnswered {
                answer: HumanAnswer::Reject { feedback },
                ..
            } => Some(said(feedback)),
            ExecutionEvent::HumanMessageEdited { message, text, .. } => {
                let ours = |a: &Asked| a.message.as_ref() == Some(message);
                if let Some(at) = self.asked.iter().position(ours) {
                    let now = self.asked_by(message, text);
                    self.asked.retain(|a| !ours(a));
                    let at = at.min(self.asked.len());
                    self.asked.splice(at..at, now);
                }
                None
            }
            ExecutionEvent::HumanMessageRemoved { message, .. } => {
                self.asked.retain(|a| a.message.as_ref() != Some(message));
                None
            }
            _ => None,
        }
    }

    /// What the human asks in a message. One that gives points to an agent says them one by one,
    /// in their words, without what HoneyPot wrote around them.
    fn asked_by(&self, message: &str, text: &str) -> Vec<Asked> {
        let texts = match before_points(text) {
            None => vec![text.to_owned()],
            Some(words) => {
                let points = self.family.record.points.iter();
                let points = points.filter(|p| holds_point(text, p.id));
                let words = Some(words).filter(|words| !words.is_empty());
                let words = words.map(str::to_owned).into_iter();
                words.chain(points.map(|p| p.text.clone())).collect()
            }
        };
        let asked = texts.into_iter().map(|text| Asked {
            message: Some(message.to_owned()),
            text,
        });
        asked.collect()
    }

    /// What the human launched the run with: the points they chose, and the task itself unless an
    /// earlier run already had it.
    fn launch(&self) -> Vec<Asked> {
        let record = self.family.record;
        let mut announced = BTreeSet::new();
        let mut points = Vec::new();
        for envelope in self.family.task {
            let TaskEvent::PointsSubmitted {
                ids,
                execution,
                sending,
                settles,
            } = &envelope.event
            else {
                continue;
            };
            if let Some(sending) = sending
                && matches!(sending.to, PointsTo::Launch { .. })
            {
                announced.insert(sending.key.as_str());
            }
            let launch = settles
                .as_ref()
                .is_none_or(|k| announced.contains(k.as_str()));
            if launch && execution == self.main {
                points.extend(ids.iter().filter_map(|id| record.point(*id)));
            }
        }
        let mut asked = Vec::new();
        let first = record.human_executions().next() == Some(self.main);
        if first || points.is_empty() {
            let text = match record.description.trim() {
                "" => &record.title,
                text => text,
            };
            asked.push(text.to_owned());
        }
        asked.extend(points.into_iter().map(|p| p.text.clone()));
        let asked = asked.into_iter();
        asked
            .map(|text| Asked {
                message: None,
                text,
            })
            .collect()
    }

    /// Who acts, and what the agent in charge says.
    fn follow(&mut self, run: &ExecutionId, envelope: &EventEnvelope<ExecutionEvent>) {
        let Some(open) = &mut self.open else {
            return;
        };
        let (agent, text) = match &envelope.event {
            ExecutionEvent::ToolCall { agent, .. } => (agent, None),
            ExecutionEvent::AgentMessage { agent, text, .. } => (agent, Some(text.trim())),
            _ => return,
        };
        if !open.agents.iter().any(|(r, a)| r == run && a == agent) {
            open.agents.push((run.clone(), agent.clone()));
        }
        let track = self.runs.get(run).and_then(|s| s.agents.get(agent));
        let chief = run == self.main && track.is_none_or(|t| t.parent.is_none());
        if let Some(text) = text.filter(|text| chief && !text.is_empty()) {
            open.said = Some(Quote {
                text: cut_text(text, LAST_WORDS_CHARS),
                execution: run.clone(),
                agent: agent.clone(),
                label: track.and_then(|t| t.label.clone()),
                at: envelope.ts,
            });
        }
    }

    /// Nothing happened for a while after `at`, or (`counted`) the batches up to `at` are
    /// already in the logbook: whatever is still open there goes on as a new batch. `task`: until
    /// when what the agents did in the task is of this batch.
    fn pause(&mut self, at: Timestamp, counted: bool, task: Timestamp) {
        if !counted && self.work() != Work::Quiet {
            return;
        }
        let Some(open) = self.open.take() else {
            return;
        };
        if counted || self.after.is_some_and(|after| at <= after) {
            return;
        }
        let span = Span {
            from: open.from,
            to: at,
        };
        // A clock set back does not say what came first in two journals: whatever the agents did
        // in the task since the last batch is of this one.
        let first = self.after.filter(|_| self.behind && self.out.is_empty());
        let task = Span {
            from: first.map_or(open.from, |after| open.from.min(just_after(after))),
            to: task,
        };
        let family = self.family;
        self.out.push(BatchClosed {
            facts: facts(
                &self.runs,
                &open.agents,
                family.record,
                &self.task,
                span,
                task,
            ),
            batch: open.id,
            number: 0,
            asked: self.asked(),
            started_at: open.from,
            ended_at: at,
            outcome: self.outcome(),
            last_words: open.said,
            upto: self.upto.clone(),
        });
    }

    fn asked(&self) -> Vec<String> {
        let texts = self
            .asked
            .iter()
            .map(|a| cut_text(&a.text, self.family.asked_chars));
        let mut texts: Vec<String> = texts.filter(|t| !t.is_empty()).collect();
        let over = texts.len().saturating_sub(MAX_ASKED);
        if over > 0 {
            texts.drain(1..=over);
        }
        texts
    }

    fn work(&self) -> Work {
        let works = self.runs.values().map(work_of);
        works.max().unwrap_or(Work::Quiet)
    }

    fn outcome(&self) -> BatchOutcome {
        use ExecutionStatus as S;
        let stopped = self.runs.values().any(|state| {
            let waits = state.agents.values().any(|a| {
                matches!(
                    a.status,
                    AgentRunStatus::WaitingMessage | AgentRunStatus::WaitingSignIn
                )
            });
            waits || state.pending.values().any(|p| failed(&p.kind))
        });
        let main = self.runs.get(self.main);
        let cut = main.is_some_and(|state| {
            let last = state.agents.values().filter(|a| a.parent.is_none());
            let last = last.max_by_key(|a| a.pulse.status_since);
            matches!(
                state.lifecycle,
                S::Failed | S::Cancelled | S::Interrupted | S::Paused | S::PausedQuota
            ) || last.is_some_and(|a| a.status == AgentRunStatus::Failed)
        });
        match stopped || cut {
            true => BatchOutcome::Interrupted,
            false => BatchOutcome::Ended,
        }
    }
}

fn failed(kind: &PendingKind) -> bool {
    matches!(
        kind,
        PendingKind::Human {
            kind: HumanRequestKind::StepFailure,
            ..
        }
    )
}

/// What the agents of one run do.
fn work_of(state: &ExecutionState) -> Work {
    use AgentRunStatus as A;
    use ExecutionStatus as S;
    if matches!(state.lifecycle, S::Interrupted | S::PausedQuota) {
        return Work::Quiet;
    }
    let mut asking = BTreeSet::new();
    let (mut held, mut over) = (false, false);
    for request in state.pending.values() {
        let agent = match &request.kind {
            PendingKind::Permission { agent, .. } => Some(agent),
            PendingKind::Human { agent, .. } => agent.as_ref(),
        };
        asking.extend(agent.map(String::as_str));
        match request.kind.waiting_status() {
            S::WaitingAnswer if !failed(&request.kind) => held = true,
            // A review, or a failure: the run waits, and this batch is done.
            _ => over = true,
        }
    }
    let mut asleep = false;
    for (id, agent) in &state.agents {
        match agent.status {
            A::Queued if state.lifecycle == S::Paused => {}
            A::Queued | A::Running if !asking.contains(id.as_str()) => return Work::Works,
            A::Asleep => asleep = true,
            A::WaitingMessage | A::WaitingSignIn => over = true,
            _ => {}
        }
    }
    let between_steps = matches!(state.lifecycle, S::Queued | S::Running);
    match () {
        () if held => Work::Held,
        // It wakes up with what its agents did.
        () if asleep => Work::Works,
        () if over => Work::Quiet,
        () if between_steps => Work::Works,
        () => Work::Quiet,
    }
}
