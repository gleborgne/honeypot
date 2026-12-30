//! The sample data of the design mockups.

use super::*;

mod conversations;
mod decisions;
mod diff;
mod execution;
mod log;
mod orchestrations;
mod tasks;

pub(super) use conversations::{converse, sample_agent_chats, sample_chats, sample_png, say};
pub(super) use decisions::{sample_decisions, sample_verdict, sample_verdict_criteria};
pub(super) use diff::{sample_diff, theme_diff, tokens_since};
pub(super) use execution::{azure_lanes, azure_steps, derived_steps};
#[cfg(not(test))]
pub(super) use log::synth_log_entry;
pub(super) use log::{clock, sample_log};
pub(super) use orchestrations::sample_orchestrations;
pub(super) use tasks::{activity, sample_tasks, task};
