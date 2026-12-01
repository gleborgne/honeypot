//! Orchestration engine (spec milestone 2).
//!
//! To be built here, with no dependency on the UI:
//! - **execution** of an orchestration *resolved* and frozen at launch (§3, "Frozen config");
//! - the 6 step types, `on_reject` + `rollback`, `on_error`, `complete_step`,
//!   evaluation of `until` conditions after each step (§7);
//! - two-level **scheduler** (global + per project), deadlock-free:
//!   an agent that is waiting gives up its slot (§3, "Scheduler") — see [`scheduler`];
//! - state recomputed from the journals (`honeypot-store`).
//!
//! Everything is testable with the fake harness (`honeypot_harness::fake`).

pub mod scheduler;
