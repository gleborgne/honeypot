//! The execution journal as the engine sees it: the append-only log, the state
//! projected from it, and the broadcast of every durable event.
//!
//! A file has one writer at most in the whole service: whoever opens a journal that is open
//! already (a run that leaves the memory while a message to it is taken back) shares it. Two
//! writers would give the same number to two events, and the second one, opened in the middle of
//! a line, would cut it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use honeypot_core::{EventEnvelope, ExecutionEvent, ExecutionId, ExecutionState, Projection};
use honeypot_store::{EventLog, StoreError};
use tokio::sync::broadcast;

use crate::error::EngineError;
use crate::events::EngineEvent;
use crate::sync::lock;

pub(crate) struct Journal {
    execution: ExecutionId,
    inner: Arc<Mutex<Writer>>,
    events: broadcast::Sender<EngineEvent>,
}

/// The only one that writes in a file, and what the file says so far.
pub(crate) struct Writer {
    log: EventLog<ExecutionEvent>,
    pub state: ExecutionState,
}

/// The writer of a file while somebody holds it. Its lock is held while the file is read, so that
/// a long journal only holds up those who want the same one.
type Slot = Arc<Mutex<Weak<Mutex<Writer>>>>;

static WRITERS: Mutex<Option<HashMap<PathBuf, Slot>>> = Mutex::new(None);

impl Writer {
    /// The writer of the file: the one at work, or a new one that replays what the file holds.
    pub fn of(path: &Path) -> Result<Arc<Mutex<Self>>, StoreError> {
        let slot = {
            let mut writers = lock(&WRITERS);
            let writers = writers.get_or_insert_default();
            // Those nobody holds, nor is opening.
            writers.retain(|_, slot| Arc::strong_count(slot) > 1 || lock(slot).strong_count() > 0);
            Arc::clone(writers.entry(path.to_path_buf()).or_default())
        };
        let mut slot = lock(&slot);
        if let Some(writer) = slot.upgrade() {
            let mut held = lock(&writer);
            // A run left behind may hold a file that changed since.
            if held.log.is_stale() {
                *held = Self::open(path)?;
            }
            drop(held);
            return Ok(writer);
        }
        let writer = Arc::new(Mutex::new(Self::open(path)?));
        *slot = Arc::downgrade(&writer);
        Ok(writer)
    }

    fn open(path: &Path) -> Result<Self, StoreError> {
        let (log, existing) = EventLog::open(path)?;
        let state = ExecutionState::replay(&existing);
        Ok(Self { log, state })
    }

    /// Appends a durable event (fsync) and folds it into the state.
    pub fn append(
        &mut self,
        event: ExecutionEvent,
    ) -> Result<EventEnvelope<ExecutionEvent>, StoreError> {
        // The last write failed, and left a part of its line or all of it.
        if self.log.is_stale() {
            let path = self.log.path().to_path_buf();
            *self = Self::open(&path)?;
        }
        let envelope = self.log.append(event)?;
        self.state.apply(&envelope);
        Ok(envelope)
    }
}

impl Journal {
    /// Opens (or creates) the journal of an execution and replays what it holds.
    pub fn open(
        path: &Path,
        execution: ExecutionId,
        events: broadcast::Sender<EngineEvent>,
    ) -> Result<Self, EngineError> {
        Ok(Self {
            execution,
            inner: Writer::of(path)?,
            events,
        })
    }

    /// Appends a durable event (fsync), folds it into the state, then broadcasts it.
    pub fn append(
        &self,
        event: ExecutionEvent,
    ) -> Result<EventEnvelope<ExecutionEvent>, EngineError> {
        // Told before the next one is written: a reader drops a number lower than one it had.
        let mut writer = lock(&self.inner);
        let envelope = writer.append(event)?;
        // No subscriber is not an error.
        let _ = self.events.send(EngineEvent::Journal {
            execution: self.execution.clone(),
            envelope: envelope.clone(),
        });
        Ok(envelope)
    }

    pub fn state(&self) -> ExecutionState {
        lock(&self.inner).state.clone()
    }

    /// Reads the state without cloning it.
    pub fn with_state<R>(&self, f: impl FnOnce(&ExecutionState) -> R) -> R {
        f(&lock(&self.inner).state)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use honeypot_core::ExecutionStatus;

    use super::*;

    fn status(status: ExecutionStatus) -> ExecutionEvent {
        ExecutionEvent::StatusChanged {
            status,
            reason: None,
        }
    }

    #[test]
    fn two_that_write_in_the_same_journal_share_its_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let open = || Journal::open(&path, "x1".into(), broadcast::channel(8).0).unwrap();
        let run = open();
        run.append(status(ExecutionStatus::Running)).unwrap();
        // The run leaves the memory: somebody opens its journal before its last event.
        let other = open();
        run.append(status(ExecutionStatus::Cancelled)).unwrap();
        other.append(status(ExecutionStatus::Cancelled)).unwrap();
        assert!(other.with_state(|state| state.is_finished()));
        run.append(status(ExecutionStatus::Cancelled)).unwrap();

        let written = honeypot_store::read_from::<ExecutionEvent>(&path, 1).unwrap();
        let seqs: Vec<u64> = written.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, [1, 2, 3, 4]);

        // Nobody holds it any more: it is read again.
        drop((run, other));
        assert_eq!(open().state().last_seq, 4);
    }

    #[test]
    fn a_journal_somebody_else_wrote_in_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let open = || Journal::open(&path, "x1".into(), broadcast::channel(8).0).unwrap();
        let left_behind = open();
        let running = || status(ExecutionStatus::Running);
        left_behind.append(running()).unwrap();
        let mut log = EventLog::<ExecutionEvent>::open(&path).unwrap().0;
        log.append(running()).unwrap();
        assert_eq!(open().append(running()).unwrap().seq, 3);
        assert_eq!(left_behind.append(running()).unwrap().seq, 4);
    }

    /// A disk that is full, or a file that cannot be flushed: the writer never heard that part of
    /// its line, or all of it, is in the file. The next event neither goes on that line nor takes
    /// its number.
    #[test]
    fn a_write_that_failed_does_not_spoil_the_next_one() {
        use std::io::Write as _;

        let running = || status(ExecutionStatus::Running);
        for whole in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("events.jsonl");
            let run = Journal::open(&path, "x1".into(), broadcast::channel(8).0).unwrap();
            run.append(running()).unwrap();
            let mut line = serde_json::to_vec(&EventEnvelope {
                v: <ExecutionEvent as honeypot_core::EventPayload>::SCHEMA_VERSION,
                seq: 2,
                ts: jiff::Timestamp::UNIX_EPOCH,
                event: running(),
            })
            .unwrap();
            match whole {
                true => line.push(b'\n'),
                false => line.truncate(20),
            }
            let mut file = std::fs::OpenOptions::new().append(true).open(&path);
            file.as_mut().unwrap().write_all(&line).unwrap();

            run.append(status(ExecutionStatus::Cancelled)).unwrap();
            let written = honeypot_store::read_from::<ExecutionEvent>(&path, 1).unwrap();
            let seqs: Vec<u64> = written.iter().map(|e| e.seq).collect();
            assert_eq!(seqs, if whole { vec![1, 2, 3] } else { vec![1, 2] });
            assert_eq!(run.state(), ExecutionState::replay(&written));
            assert!(run.with_state(|state| state.is_finished()));
        }
    }

    #[test]
    fn a_journal_opened_while_another_writes_loses_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.jsonl");
        let open = || Journal::open(&path, "x1".into(), broadcast::channel(8).0).unwrap();
        let run = open();
        std::thread::scope(|threads| {
            threads.spawn(|| {
                for _ in 0..50 {
                    run.append(status(ExecutionStatus::Running)).unwrap();
                }
            });
            for _ in 0..50 {
                open().append(status(ExecutionStatus::Running)).unwrap();
            }
        });
        let written = honeypot_store::read_from::<ExecutionEvent>(&path, 1).unwrap();
        let seqs: Vec<u64> = written.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, (1..=100).collect::<Vec<u64>>());
    }
}
