//! What was asked of a task, to change it.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{ImageBody, ImageLink};

/// `GET /api/tasks/{id}/request`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RequestEditView {
    pub title: String,
    /// Markdown, without the links of `files` at its end.
    pub text: String,
    pub files: Vec<ImageLink>,
    /// Sent back as is: what somebody else changed meanwhile is not written over.
    pub seen: String,
}

/// `POST /api/tasks/{id}/request`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct RequestEditBody {
    /// Like `MessageBody::key`.
    pub key: String,
    pub title: String,
    pub text: String,
    /// The names of the files to take away.
    #[serde(default)]
    pub removed: Vec<String>,
    #[serde(default)]
    pub images: Vec<ImageBody>,
    pub seen: String,
}
