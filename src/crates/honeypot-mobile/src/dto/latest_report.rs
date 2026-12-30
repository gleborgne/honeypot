//! The last report of a task: the first thing to read when coming back to it.

use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LatestReportView {
    /// The document to open.
    pub document: String,
    pub title: String,
    pub when: String,
    pub unread: bool,
    /// Its conclusion.
    pub text: Option<String>,
    /// What it asks of the human, or warns them of.
    pub attention: Option<String>,
    /// "3 files changed since".
    pub changed: Option<String>,
    /// To read before the review the task waits for.
    pub first: bool,
}
