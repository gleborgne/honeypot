//! The logbook of a task: its batches, latest last, each with its note.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::TaskState;
use crate::batch::{BatchFacts, BatchId, BatchNote, BatchOutcome, Quote};
use crate::event::{BatchClosed, BatchNoted};
use crate::{Actor, ExecutionId};

/// Most batches kept in the state of a task; the journal has them all.
pub const MAX_BATCHES: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchEntry {
    pub batch: BatchId,
    /// Its place among all the batches of the task, from 1.
    pub number: u32,
    #[serde(default)]
    pub asked: Vec<String>,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
    pub outcome: BatchOutcome,
    #[serde(default)]
    pub facts: BatchFacts,
    #[serde(default)]
    pub last_words: Option<Quote>,
    /// The latest text written about it.
    #[serde(default)]
    pub note: Option<NoteRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteRecord {
    #[serde(flatten)]
    pub note: BatchNote,
    pub by: Actor,
    pub at: Timestamp,
}

/// Where the task stands, in the words of the last note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    pub text: String,
    pub by: Actor,
    pub at: Timestamp,
    pub batch: BatchId,
}

/// Short, attributed snapshot for the board. The full note stays in the logbook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recap {
    #[serde(default)]
    pub noted_at: Option<Timestamp>,
    pub batch: BatchId,
    pub ended_at: Timestamp,
    pub note: BatchNote,
}

impl TaskState {
    pub fn recap(&self, leading: &ExecutionId) -> Option<Recap> {
        let run = self.main_run(leading);
        let entry = self
            .logbook
            .iter()
            .rev()
            .find(|e| self.main_run(&e.batch.execution()) == run)?;
        // Do not skip over a newer batch still awaiting its note.
        let note = &entry.note.as_ref()?.note;
        let lines = |items: &[String], limit| {
            items
                .iter()
                .filter(|s| !s.trim().is_empty())
                .take(limit)
                .map(|s| crate::batch::cut_text(s, 200))
                .collect()
        };
        Some(Recap {
            noted_at: Some(entry.note.as_ref()?.at),
            batch: entry.batch.clone(),
            ended_at: entry.ended_at,
            note: BatchNote {
                focus: note.focus.clone(),
                done: lines(&note.done, 2),
                left: lines(&note.left, 1),
                decide: lines(&note.decide, 1),
                now: note
                    .now
                    .as_ref()
                    .filter(|s| !s.trim().is_empty())
                    .map(|s| crate::batch::cut_text(s, 200)),
            },
        })
    }

    pub(super) fn batch_closed(&mut self, closed: &BatchClosed) {
        let main = self.main_run(&closed.batch.execution());
        let known = self.batches_until.get(&main);
        // Already there: the same end was found twice.
        if known.is_some_and(|until| closed.ended_at <= *until)
            || self.batch(&closed.batch).is_some()
        {
            return;
        }
        self.batches_until.insert(main, closed.ended_at);
        self.logbook.push(BatchEntry {
            batch: closed.batch.clone(),
            number: closed.number,
            asked: closed.asked.clone(),
            started_at: closed.started_at,
            ended_at: closed.ended_at,
            outcome: closed.outcome,
            facts: closed.facts.clone(),
            last_words: closed.last_words.clone(),
            note: None,
        });
        let over = self.logbook.len().saturating_sub(MAX_BATCHES);
        self.logbook.drain(..over);
        self.logbook_more += over as u32;
    }

    pub(super) fn batch_noted(&mut self, noted: &BatchNoted, at: Timestamp) {
        let mut entries = self.logbook.iter_mut();
        let Some(entry) = entries.find(|e| e.batch == noted.batch) else {
            return;
        };
        entry.note = Some(NoteRecord {
            note: noted.note.clone(),
            by: noted.by.clone(),
            at,
        });
        self.standing = self.logbook.iter().rev().find_map(|entry| {
            let record = entry.note.as_ref()?;
            let now = record.note.now.as_ref()?;
            Some(Standing {
                text: now.clone(),
                by: record.by.clone(),
                at: record.at,
                batch: entry.batch.clone(),
            })
        });
    }

    pub fn batch(&self, id: &BatchId) -> Option<&BatchEntry> {
        self.logbook.iter().find(|e| e.batch == *id)
    }

    /// The number the next batch takes.
    pub fn next_batch_number(&self) -> u32 {
        self.logbook_more + self.logbook.len() as u32 + 1
    }

    /// The run the human started at the top of `execution`.
    pub fn main_run(&self, execution: &ExecutionId) -> ExecutionId {
        let mut run = execution;
        let runs = self.record.as_ref().map_or(&[][..], |r| &r.executions);
        // A run always comes after the one that started it.
        for known in runs.iter().rev() {
            if known.execution == *run
                && let Some(origin) = &known.origin
            {
                run = &origin.execution;
            }
        }
        run.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::Projection;
    use crate::projection::test_util::envelopes;
    use crate::{RunOrigin, TaskEvent};

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + second).unwrap()
    }

    fn closed(run: &str, seq: u64, number: u32, end: i64) -> TaskEvent {
        TaskEvent::BatchClosed(Box::new(BatchClosed {
            batch: BatchId::new(&run.into(), seq),
            number,
            asked: vec!["Do it".into()],
            started_at: at(end - 5),
            ended_at: at(end),
            outcome: BatchOutcome::Ended,
            facts: BatchFacts::default(),
            last_words: None,
            upto: Default::default(),
        }))
    }

    fn noted(run: &str, seq: u64, now: Option<&str>, by: Actor) -> TaskEvent {
        TaskEvent::BatchNoted(BatchNoted {
            batch: BatchId::new(&run.into(), seq),
            note: BatchNote {
                focus: None,
                done: vec!["Done".into()],
                now: now.map(str::to_owned),
                ..BatchNote::default()
            },
            by,
        })
    }

    fn created() -> TaskEvent {
        serde_json::from_value(serde_json::json!({
            "type": "task_created", "task": "t", "title": "Task"
        }))
        .unwrap()
    }

    fn state(events: Vec<TaskEvent>) -> TaskState {
        TaskState::replay(&envelopes(
            std::iter::once(created()).chain(events).collect(),
        ))
    }

    #[test]
    fn recap_never_crosses_runs_or_skips_an_unwritten_note() {
        let s = state(vec![
            closed("a", 1, 1, 10),
            noted("a", 1, Some("Old"), Actor::Concierge),
            closed("b", 1, 2, 20),
            noted("b", 1, Some("Other"), Actor::Concierge),
            closed("a", 2, 3, 30),
        ]);
        assert_eq!(
            s.recap(&"b".into()).unwrap().note.now.as_deref(),
            Some("Other")
        );
        assert!(s.recap(&"a".into()).is_none());
        assert!(s.recap(&"c".into()).is_none());
    }

    #[test]
    fn a_batch_enters_once_and_the_last_note_wins() {
        let state = state(vec![
            closed("a", 1, 1, 10),
            closed("a", 1, 2, 12),
            closed("a", 9, 2, 10),
            noted("a", 1, Some("Half way"), Actor::Concierge),
            noted("a", 1, Some("Ready"), Actor::Human),
            noted("b", 1, Some("Nobody knows it"), Actor::Human),
        ]);
        assert_eq!(state.logbook.len(), 1);
        let note = state.logbook[0].note.as_ref().unwrap();
        assert_eq!(note.by, Actor::Human);
        let standing = state.standing.as_ref().unwrap();
        assert_eq!(
            (standing.text.as_str(), &standing.batch),
            ("Ready", &BatchId::from("a-1"))
        );
    }

    #[test]
    fn the_standing_comes_from_the_last_batch_that_has_one() {
        let state = state(vec![
            closed("a", 1, 1, 10),
            closed("b", 1, 2, 11),
            noted("b", 1, Some("Second"), Actor::Concierge),
            noted("a", 1, Some("First"), Actor::Human),
        ]);
        assert_eq!(state.standing.unwrap().text, "Second");
    }

    #[test]
    fn only_the_last_batches_stay() {
        let batches = (1..=60).map(|n| closed("a", n, n as u32, n as i64));
        let state = state(batches.collect());
        assert_eq!((state.logbook.len(), state.logbook_more), (50, 10));
        assert_eq!(state.logbook[0].number, 11);
        assert_eq!(state.next_batch_number(), 61);
        // Out of the list, it is still not written twice.
        assert_eq!(state.batches_until[&"a".into()], at(60));
    }

    #[test]
    fn a_run_belongs_to_the_one_the_human_started() {
        let run = |id: &str, above: Option<&str>| TaskEvent::ExecutionCreated {
            chat: None,
            execution: id.into(),
            project: "p".into(),
            orchestration: "o".into(),
            origin: above.map(|above| RunOrigin {
                execution: above.into(),
                agent: "lead-1".into(),
                key: id.into(),
                title: id.into(),
                prompt: String::new(),
            }),
        };
        let state = state(vec![
            run("a", None),
            run("b", Some("a")),
            run("x", None),
            run("c", Some("b")),
        ]);
        assert_eq!(state.main_run(&"c".into()), "a".into());
        assert_eq!(state.main_run(&"x".into()), "x".into());
        assert_eq!(state.main_run(&"unknown".into()), "unknown".into());
    }
}
