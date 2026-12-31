//! Live state storage (spec §3, "File-based storage").
//!
//! - [`DataLayout`]: where each file lives in the app's data folder.
//! - [`TaskLayout`]: the same for the folder of one task.
//! - [`EventLog`]: an append-only JSONL journal, with `fsync` on every durable event.
//! - [`read_from`]: read-only access to a journal from a given `seq` (rewind, catch-up).
//! - [`SnapshotStore`]: atomic snapshots of projected states, and
//!   [`SnapshotStore::restore`] = latest usable snapshot + replay of the tail.
//! - [`migrate_to_task_folders`]: conversion of a data folder of an older version.
//! - [`MachineSettings`]: the machine settings file (root folder, language, notifications,
//!   harness limits).
//! - [`MachineIdentity`]: the id and the name of this machine.
//! - [`VisitStore`]: until when the human saw what the tasks did.
//! - [`private_notes`], [`private_points`], [`review_draft`], [`remarks`], [`ignored_files`]: what the human
//!   keeps beside the journal of a task.
//! - [`MemoryStore`]: what a project remembers.
//! - [`AccountBook`]: the accounts added to a harness, without their sign-in.
//!
//! No database: a single process writes (the service).

mod accounts;
mod event_log;
mod ignored_files;
mod json_file;
mod layout;
mod machine;
mod migrate;
mod private_drafts;
pub mod private_file;
mod private_notes;
mod project_memory;
mod remarks;
pub mod secret;
mod settings;
mod snapshot;
mod visit;

pub use accounts::{AccountBook, AccountsError, HarnessBook, KnownAccount};
pub use event_log::{EventLog, JournalTail, StoreError, TranscriptJournal, read_from};
pub use ignored_files::{ignore_file, ignored_files};
pub use json_file::{read_json, write_json};
pub use layout::{DataLayout, TaskLayout};
pub use machine::MachineIdentity;
pub use migrate::{MigrationReport, migrate_to_task_folders};
pub use private_drafts::{
    DraftWrite, private_points, review_draft, write_private_points, write_review_draft,
};
pub use private_notes::{add_private_note, private_notes, remove_private_note};
pub use project_memory::{MemoryStore, NewProposal};
pub use remarks::{remarks, write_remarks};
pub use settings::{
    ConciergeSettings, HarnessLimits, LANGUAGES, MAX_CONCIERGE_WAKE_MINUTES,
    MAX_CONCIERGE_WAKEUPS_PER_DAY, MAX_HUMAN_WAIT_HOURS, MAX_LONG_WAIT_MINUTES,
    MAX_NO_PROGRESS_MINUTES, MAX_REPEATED_ERROR_COUNT, MachineSettings, MobileSettings,
    NotificationSettings, SETTINGS_VERSION, SettingsError, StallAlertSettings, parse_quota_key,
};
pub use snapshot::{Restored, SNAPSHOT_FORMAT_VERSION, SnapshotStore};
pub use visit::VisitStore;
