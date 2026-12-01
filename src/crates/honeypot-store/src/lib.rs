//! Live state storage (spec §3, "File-based storage").
//!
//! - [`DataLayout`]: where each file lives in the app's data folder.
//! - [`EventLog`]: an append-only JSONL journal, with `fsync` on every durable event.
//!
//! No database: a single process writes (the service).

mod event_log;
mod layout;

pub use event_log::{EventLog, StoreError};
pub use layout::DataLayout;
