//! Live state storage (spec §3, "File-based storage").
//!
//! - [`DataLayout`]: where each file lives in the app's data folder.
//! - [`EventLog`]: an append-only JSONL journal, with `fsync` on every durable event.
//! - [`read_from`]: read-only access to a journal from a given `seq` (rewind, catch-up).
//! - [`SnapshotStore`]: atomic snapshots of projected states, and
//!   [`SnapshotStore::restore`] = latest usable snapshot + replay of the tail.
//!
//! No database: a single process writes (the service).

mod event_log;
mod layout;
mod snapshot;

pub use event_log::{EventLog, StoreError, read_from};
pub use layout::DataLayout;
pub use snapshot::{Restored, SNAPSHOT_FORMAT_VERSION, SnapshotStore};
