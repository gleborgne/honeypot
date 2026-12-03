//! Live state storage (spec §3, "File-based storage").
//!
//! - [`DataLayout`]: where each file lives in the app's data folder.
//! - [`EventLog`]: an append-only JSONL journal, with `fsync` on every durable event.
//! - [`read_from`]: read-only access to a journal from a given `seq` (rewind, catch-up).
//! - [`SnapshotStore`]: atomic snapshots of projected states, and
//!   [`SnapshotStore::restore`] = latest usable snapshot + replay of the tail.
//! - [`MachineSettings`]: the machine settings file (root folder, language, notifications,
//!   harness limits).
//!
//! No database: a single process writes (the service).

mod event_log;
mod layout;
mod settings;
mod snapshot;

pub use event_log::{EventLog, StoreError, read_from};
pub use layout::DataLayout;
pub use settings::{
    ConciergeSettings, HarnessLimits, LANGUAGES, MAX_CONCIERGE_WAKE_MINUTES,
    MAX_CONCIERGE_WAKEUPS_PER_DAY, MAX_HUMAN_WAIT_HOURS, MAX_LONG_WAIT_MINUTES,
    MAX_NO_PROGRESS_MINUTES, MAX_REPEATED_ERROR_COUNT, MachineSettings, NotificationSettings,
    SETTINGS_VERSION, SettingsError, StallAlertSettings, parse_quota_key,
};
pub use snapshot::{Restored, SNAPSHOT_FORMAT_VERSION, SnapshotStore};
