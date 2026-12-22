//! Two-level agent scheduler (spec §3 "Scheduler") and the `run_check` lock (§8).
//!
//! The design has two layers:
//!
//! - [`Scheduler`] and [`CheckLockTable`]: pure, synchronous, deterministic state
//!   machines. They never read the clock (callers pass `now`), never spawn, never
//!   block. All the decision logic lives here and is unit-tested directly.
//! - [`SchedulerHandle`] and [`CheckLocks`]: thin tokio wrappers that turn grants
//!   into awaited futures and RAII guards ([`Permit`], [`CheckGuard`]).
//!
//! # Scheduling rules
//!
//! An agent run gets a slot only when **both levels** agree:
//!
//! - **global**: the total running count is below the total limit, the running
//!   count of its harness/account ([`QuotaKey`]) is below that key's limit, and
//!   the key is not paused (quota exhausted);
//! - **project**: the project's running count is below its limit.
//!
//! Order of grants within one [`Scheduler::schedule`] call:
//!
//! 1. agents **resuming** after a wait (they yielded their slot), first come
//!    first served, ahead of any fresh request;
//! 2. fresh requests, **round-robin across projects** (one grant per project per
//!    turn, the cursor starting after the last served project). Each project
//!    picks its best admissible request: highest priority first, then oldest.
//!    A request blocked only by its own harness quota does not block requests of
//!    the same project that use another harness.
//!
//! Only *working* agents hold a slot. An agent that waits (supervisor in
//! `wait_agent`, `ask_human`, permission request) calls `yield_slot`, which
//! frees its slot; `resume` puts it back in the queue with priority. This is
//! what prevents supervisors from starving their own sub-agents.
//!
//! Lowering a limit at runtime never preempts running agents: it only stops new
//! grants until the count is back under the limit.

mod check_lock;
mod runtime;
mod state;

#[cfg(test)]
mod property_tests;

pub use check_lock::{CheckLockTable, CheckTicket};
pub use runtime::{CheckGuard, CheckLocks, PendingAgent, Permit, SchedulerHandle, YieldedAgent};
pub use state::{
    AgentRequest, AgentRunId, AgentState, LongWait, QueueReason, QueuedAgent, QuotaKey, QuotaUsage,
    Scheduler, SchedulerError, SchedulerLimits, WaitReason,
};
