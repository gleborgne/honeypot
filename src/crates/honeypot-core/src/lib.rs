//! HoneyPot domain types.
//!
//! This crate depends on neither the UI, nor storage, nor any specific harness.
//! All other crates build on it (spec §3: "UI-independent core").

pub mod event;
pub mod harness;
pub mod ids;
pub mod status;

pub use event::{EventEnvelope, EventPayload, ExecutionEvent, GlobalEvent, ProjectEvent};
pub use harness::HarnessKind;
pub use ids::{ChatId, ExecutionId, ProjectId, StepId, TaskId};
pub use status::{ExecutionStatus, KanbanColumn, StepState};
