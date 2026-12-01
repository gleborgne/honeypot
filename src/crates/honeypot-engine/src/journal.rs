//! The execution journal as the engine sees it: the append-only log, the state
//! projected from it, and the broadcast of every durable event.

use std::path::Path;
use std::sync::Mutex;

use honeypot_core::{EventEnvelope, ExecutionEvent, ExecutionId, ExecutionState, Projection};
use honeypot_store::EventLog;
use tokio::sync::broadcast;

use crate::error::EngineError;
use crate::events::EngineEvent;
use crate::sync::lock;

pub(crate) struct Journal {
    execution: ExecutionId,
    inner: Mutex<Inner>,
    events: broadcast::Sender<EngineEvent>,
}

struct Inner {
    log: EventLog<ExecutionEvent>,
    state: ExecutionState,
}

impl Journal {
    /// Opens (or creates) the journal of an execution and replays what it holds.
    pub fn open(
        path: &Path,
        execution: ExecutionId,
        events: broadcast::Sender<EngineEvent>,
    ) -> Result<Self, EngineError> {
        let (log, existing) = EventLog::open(path)?;
        let state = ExecutionState::replay(&existing);
        Ok(Self {
            execution,
            inner: Mutex::new(Inner { log, state }),
            events,
        })
    }

    /// Appends a durable event (fsync), folds it into the state, then broadcasts it.
    pub fn append(
        &self,
        event: ExecutionEvent,
    ) -> Result<EventEnvelope<ExecutionEvent>, EngineError> {
        let envelope = {
            let mut inner = lock(&self.inner);
            let envelope = inner.log.append(event)?;
            inner.state.apply(&envelope);
            envelope
        };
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
