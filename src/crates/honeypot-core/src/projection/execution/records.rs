//! Files and checkpoints produced by an execution.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::StepId;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactRecord {
    pub step: StepId,
    pub name: String,
    pub seq: u64,
    pub written_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckpointRecord {
    pub step: StepId,
    pub repo: String,
    pub git_ref: String,
    pub seq: u64,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestoreRecord {
    pub step: StepId,
    pub repo: String,
    pub git_ref: String,
    pub safety_ref: Option<String>,
    pub seq: u64,
    pub restored_at: Timestamp,
}
