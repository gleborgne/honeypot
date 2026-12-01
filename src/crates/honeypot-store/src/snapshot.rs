//! Snapshots of projected states (spec §3: "load the latest snapshot, then replay
//! the events after it").
//!
//! A snapshot is a **cache**: the journal stays the only source of truth. So a
//! snapshot that cannot be used (corrupt, other format, other state version, ahead of
//! the journal) is simply skipped, and the state is rebuilt from an older snapshot or
//! from a full replay. No conversion of old snapshots is ever needed.
//!
//! One file per snapshot, `<seq on 20 digits>.json`, written atomically: temporary
//! file, `fsync`, rename, then `fsync` of the folder (Unix).

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use honeypot_core::event::EventEnvelope;
use honeypot_core::projection::Projection;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::event_log::{StoreError, read_from};

/// Version of the snapshot file layout (the envelope below, not the state inside).
pub const SNAPSHOT_FORMAT_VERSION: u32 = 1;

const EXTENSION: &str = "json";
const TMP_SUFFIX: &str = ".tmp";

#[derive(Serialize, Deserialize)]
struct SnapshotFile<S> {
    format: u32,
    /// [`Projection::STATE_VERSION`] of the state at write time.
    state_version: u32,
    /// Last event folded into `state`.
    seq: u64,
    taken_at: Timestamp,
    state: S,
}

/// Snapshots folder of one journal (e.g. [`crate::DataLayout::project_snapshots`]).
#[derive(Debug, Clone)]
pub struct SnapshotStore {
    dir: PathBuf,
}

/// A state rebuilt from a snapshot and/or the journal.
#[derive(Debug, Clone, PartialEq)]
pub struct Restored<P> {
    pub state: P,
    /// Last event folded into `state` (0 for an empty journal).
    pub seq: u64,
    /// Snapshot used as the starting point, if any.
    pub from_snapshot: Option<u64>,
}

impl SnapshotStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Writes `state`, which covers the events up to `seq` included, atomically.
    pub fn write<P: Projection>(&self, seq: u64, state: &P) -> Result<PathBuf, StoreError> {
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| StoreError::Io { path, source }
        };
        fs::create_dir_all(&self.dir).map_err(io(&self.dir))?;

        let file = SnapshotFile {
            format: SNAPSHOT_FORMAT_VERSION,
            state_version: P::STATE_VERSION,
            seq,
            taken_at: Timestamp::now(),
            state,
        };
        let bytes = serde_json::to_vec(&file)?;

        let target = self.path_for(seq);
        let tmp = target.with_extension(format!("{EXTENSION}{TMP_SUFFIX}"));
        {
            let mut out = File::create(&tmp).map_err(io(&tmp))?;
            out.write_all(&bytes).map_err(io(&tmp))?;
            out.sync_all().map_err(io(&tmp))?;
        }
        fs::rename(&tmp, &target).map_err(io(&target))?;
        sync_dir(&self.dir).map_err(io(&self.dir))?;
        Ok(target)
    }

    /// Sequence numbers of the snapshots present, newest first.
    pub fn list(&self) -> Result<Vec<u64>, StoreError> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(StoreError::Io {
                    path: self.dir.clone(),
                    source,
                });
            }
        };
        let mut seqs: Vec<u64> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension()? != EXTENSION {
                    return None;
                }
                path.file_stem()?.to_str()?.parse().ok()
            })
            .collect();
        seqs.sort_unstable_by(|a, b| b.cmp(a));
        Ok(seqs)
    }

    /// Reads the snapshot at `seq`. `None` if it is unusable (corrupt, other format
    /// or state version): the caller falls back to an older one.
    pub fn read<P: Projection>(&self, seq: u64) -> Option<P> {
        let path = self.path_for(seq);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) => {
                tracing::warn!(path = %path.display(), %err, "snapshot unreadable");
                return None;
            }
        };
        let file: SnapshotFile<P> = match serde_json::from_slice(&bytes) {
            Ok(file) => file,
            Err(err) => {
                tracing::warn!(path = %path.display(), %err, "corrupt snapshot ignored");
                return None;
            }
        };
        if file.format != SNAPSHOT_FORMAT_VERSION
            || file.state_version != P::STATE_VERSION
            || file.seq != seq
        {
            tracing::info!(
                path = %path.display(),
                format = file.format,
                state_version = file.state_version,
                "snapshot from another version ignored"
            );
            return None;
        }
        Some(file.state)
    }

    /// Keeps the `keep` newest snapshots, deletes the others and leftover temporary files.
    pub fn prune(&self, keep: usize) -> Result<(), StoreError> {
        for seq in self.list()?.into_iter().skip(keep) {
            let path = self.path_for(seq);
            fs::remove_file(&path).map_err(|source| StoreError::Io { path, source })?;
        }
        if let Ok(entries) = fs::read_dir(&self.dir) {
            for entry in entries.filter_map(Result::ok) {
                let path = entry.path();
                if path.to_string_lossy().ends_with(TMP_SUFFIX) {
                    let _ = fs::remove_file(path);
                }
            }
        }
        Ok(())
    }

    fn path_for(&self, seq: u64) -> PathBuf {
        self.dir.join(format!("{seq:020}.{EXTENSION}"))
    }

    /// Rebuilds a state from the journal at `journal`: latest usable snapshot, then
    /// the events after it. Only the tail of the journal is decoded.
    pub fn restore<P: Projection>(&self, journal: &Path) -> Result<Restored<P>, StoreError> {
        for snap_seq in self.list()? {
            let Some(mut state) = self.read::<P>(snap_seq) else {
                continue;
            };
            if snap_seq == 0 {
                return Ok(fold(state, Some(0), 0, &read_from(journal, 1)?));
            }
            // Read from the snapshot's own seq to check that the journal does contain it.
            let events = read_from::<P::Event>(journal, snap_seq)?;
            match events.first() {
                Some(first) if first.seq == snap_seq => {
                    for envelope in &events[1..] {
                        state.apply(envelope);
                    }
                    let seq = events.last().map_or(snap_seq, |e| e.seq);
                    return Ok(Restored {
                        state,
                        seq,
                        from_snapshot: Some(snap_seq),
                    });
                }
                _ => warn_ahead(&self.dir, snap_seq),
            }
        }
        Ok(fold(P::default(), None, 0, &read_from(journal, 1)?))
    }

    /// Same as [`Self::restore`], for events already in memory (as returned by
    /// [`crate::EventLog::open`]). `events` must be sorted by `seq`.
    pub fn restore_from_events<P: Projection>(
        &self,
        events: &[EventEnvelope<P::Event>],
    ) -> Result<Restored<P>, StoreError> {
        for snap_seq in self.list()? {
            let Some(state) = self.read::<P>(snap_seq) else {
                continue;
            };
            if snap_seq == 0 {
                return Ok(fold(state, Some(0), 0, events));
            }
            match events.binary_search_by_key(&snap_seq, |e| e.seq) {
                Ok(index) => {
                    return Ok(fold(state, Some(snap_seq), snap_seq, &events[index + 1..]));
                }
                Err(_) => warn_ahead(&self.dir, snap_seq),
            }
        }
        Ok(fold(P::default(), None, 0, events))
    }
}

fn fold<P: Projection>(
    mut state: P,
    from_snapshot: Option<u64>,
    start_seq: u64,
    events: &[EventEnvelope<P::Event>],
) -> Restored<P> {
    for envelope in events {
        state.apply(envelope);
    }
    Restored {
        state,
        seq: events.last().map_or(start_seq, |e| e.seq),
        from_snapshot,
    }
}

fn warn_ahead(dir: &Path, seq: u64) {
    tracing::warn!(
        dir = %dir.display(),
        seq,
        "snapshot does not match the journal (event missing), ignored"
    );
}

/// Makes the rename durable. Directories cannot be opened as files on Windows,
/// where NTFS journals the rename itself.
fn sync_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        File::open(dir)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}
