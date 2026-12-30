//! The concierge (spec §17): the daily digest, in mode `inform`.
//!
//! - Its journal is `<data>/concierge/events.jsonl` ([`ConciergeEvent`]), its notebook
//!   `<data>/concierge/notebook.md`. Nothing is written to the root folder but its agent file.
//! - It is on unless the machine settings (`concierge.enabled`) say no. `agents/concierge.yaml`
//!   says what it runs on; without this file, HoneyPot chooses ([`automatic`]).
//! - A wake-up is one short agent session ([`honeypot_engine::Engine::run_concierge`]): it reads
//!   compact cards about the tasks through its MCP tools ([`Host`]) and publishes the digest
//!   with `post_note`. One wake-up at a time, within a daily budget.
//! - The digest is due once per local day at `digest_time`; a start after that time without a
//!   digest that day catches up ([`honeypot_core::concierge::digest_due`]).
//!
//! Clients follow it through `GET /concierge` and the `concierge_changed` frame.

use std::time::Duration;

#[cfg(doc)]
use honeypot_core::concierge::ConciergeEvent;
#[cfg(doc)]
use tools::Host;

mod agent_file;
mod automatic;
mod journal;
mod task_reading;
mod tools;
mod view;
mod wake;

/// Largest notebook the concierge may write.
pub const NOTEBOOK_MAX_BYTES: usize = 8 * 1024;
/// Largest digest.
pub const DIGEST_MAX_BYTES: usize = 4 * 1024;
/// Largest part of an artifact `read_artifact` returns.
const ARTIFACT_MAX_BYTES: usize = 8 * 1024;
/// Journal events `read_log_excerpt` returns by default, and at most.
const LOG_DEFAULT_EVENTS: u32 = 20;
const LOG_MAX_EVENTS: u32 = 50;
/// Longest text of one card field (notes, errors, prompts, log lines).
const EXCERPT_CHARS: usize = 300;
/// Most tasks in an overview, and most finished executions.
const OVERVIEW_MAX_TASKS: usize = 40;
const OVERVIEW_MAX_FINISHED: usize = 30;
/// Most executions in the card of one task, those its agents started included.
const EXECUTIONS_IN_DIGEST: usize = 15;
/// How often the schedule is checked (and the status, for the `concierge_changed` frame).
const CHECK_EVERY: Duration = Duration::from_secs(30);

/// The first `max` characters of `text`, with `…` when cut.
pub(crate) fn excerpt(text: &str, max: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(max) {
        Some((ix, _)) => format!("{}…", &text[..ix]),
        None => text.to_owned(),
    }
}

/// The first `max` bytes of `text` (on a character boundary), and whether it was cut.
fn head_bytes(text: &str, max: usize) -> (&str, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
use honeypot_core::concierge::{ConciergeEvent, WakeFailure, WakeTrigger};
#[cfg(test)]
use honeypot_core::{EventEnvelope, HarnessKind};
#[cfg(test)]
use jiff::Timestamp;
#[cfg(test)]
use journal::unfinished;
#[cfg(test)]
use std::path::Path;
#[cfg(test)]
use task_reading::safe_relative;
#[cfg(test)]
use wake::wake_prompt;

pub use agent_file::{AgentFile, agent_file};
pub(crate) use agent_file::{agent_now, is_on, small_jobs_agent};
use agent_file::{enabled, resolved, usable};
pub use journal::{ConciergeRuntime, JOB_PREFIX, WakeSession};
use journal::{Fingerprint, LiveWake, published};
pub(crate) use task_reading::read_log_excerpt;
use task_reading::{overview, read_artifact, task_digest};
pub use tools::install;
pub(crate) use tools::write_notebook;
pub use view::{DigestView, changed, view};
pub(crate) use wake::language_name;
pub use wake::{WakeRefusal, run_schedule, wake};
