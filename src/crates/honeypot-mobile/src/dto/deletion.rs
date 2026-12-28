//! The deletion of a task: what would be lost, then what the human accepts to lose.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `GET /api/tasks/{id}/deletion`: what the sheet says before anything is deleted.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DeletionView {
    /// Sent back with [`DeleteTaskBody`]: it changes with the work at risk.
    pub token: String,
    /// Agents still work: they would be stopped. Sent back too.
    pub running: bool,
    pub title: String,
    pub text: Vec<String>,
    /// The words above `lost`; `None` when nothing would be lost.
    pub lost_title: Option<String>,
    pub lost: Vec<LostWork>,
    /// "and 3 more".
    pub more: Option<String>,
    pub button: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LostWork {
    /// "3 changed files, not committed yet".
    pub what: String,
    /// The repository, and the branch or the name of the folder.
    pub place: String,
}

/// `POST /api/tasks/{id}/delete`. More would be lost than what was shown: 409
/// `deletion_unconfirmed`, and nothing is deleted.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct DeleteTaskBody {
    pub token: String,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DeletedView {
    /// The task is deleted, but something of it is still on the PC.
    pub warning: Option<String>,
}
