//! The logbook of a task: what each batch of work changed, and the short text written about it.
//!
//! Version 2 of the task journal. Nothing older changes shape, but an older HoneyPot cannot read
//! these two lines: the version tells it so in plain words.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::batch::{BatchFacts, BatchId, BatchNote, BatchOutcome, Quote};
use crate::{Actor, ExecutionId};

/// A batch of work is over and it changed something. Only what HoneyPot observed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchClosed {
    pub batch: BatchId,
    /// Its place in the logbook of the task, from 1.
    pub number: u32,
    /// What the human asked, in their words, shortened.
    #[serde(default)]
    pub asked: Vec<String>,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
    pub outcome: BatchOutcome,
    #[serde(default)]
    pub facts: BatchFacts,
    /// The last message of the agent in charge, shortened.
    #[serde(default)]
    pub last_words: Option<Quote>,
    /// The number of the last event of each run that is counted, this batch included. Its time
    /// does not say it: the clock of a machine can go back.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub upto: BTreeMap<ExecutionId, u64>,
}

/// The text of a batch. The latest one wins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchNoted {
    pub batch: BatchId,
    pub note: BatchNote,
    /// The concierge or the human.
    pub by: Actor,
}
