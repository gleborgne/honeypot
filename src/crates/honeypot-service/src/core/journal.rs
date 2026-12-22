//! A journal and the state projected from it.

use crate::config::SnapshotPolicy;
use honeypot_core::{EventEnvelope, Projection};
use honeypot_store::{EventLog, SnapshotStore, StoreError};
use std::path::PathBuf;

/// A journal opened for writing, with the state projected from it.
pub struct Journal<P: Projection> {
    log: EventLog<P::Event>,
    state: P,
    snapshots: SnapshotStore,
    last_seq: u64,
    since_snapshot: u64,
    policy: SnapshotPolicy,
}

impl<P: Projection> Journal<P> {
    /// Opens the journal and rebuilds the state: latest usable snapshot + replay of
    /// the tail. Also returns the snapshot used, if any.
    pub fn open(
        path: PathBuf,
        snapshots_dir: PathBuf,
        policy: SnapshotPolicy,
    ) -> Result<(Self, Option<u64>), StoreError> {
        let (log, events) = EventLog::<P::Event>::open(&path)?;
        let snapshots = SnapshotStore::new(snapshots_dir);
        let restored = snapshots.restore_from_events::<P>(&events)?;
        let since_snapshot = restored.seq - restored.from_snapshot.unwrap_or(0);
        Ok((
            Self {
                log,
                state: restored.state,
                snapshots,
                last_seq: restored.seq,
                since_snapshot,
                policy,
            },
            restored.from_snapshot,
        ))
    }

    pub fn state(&self) -> &P {
        &self.state
    }

    pub fn append(&mut self, event: P::Event) -> Result<EventEnvelope<P::Event>, StoreError> {
        let envelope = self.log.append(event)?;
        self.state.apply(&envelope);
        self.last_seq = envelope.seq;
        self.since_snapshot += 1;
        if self.since_snapshot >= self.policy.every
            && let Err(e) = self.snapshot()
        {
            tracing::warn!(path = %self.log.path().display(), error = %e, "snapshot failed");
        }
        Ok(envelope)
    }

    /// Writes a snapshot of the current state and prunes the old ones.
    pub fn snapshot(&mut self) -> Result<(), StoreError> {
        if self.last_seq == 0 || self.since_snapshot == 0 {
            return Ok(());
        }
        self.snapshots.write(self.last_seq, &self.state)?;
        self.snapshots.prune(self.policy.keep)?;
        self.since_snapshot = 0;
        Ok(())
    }
}
