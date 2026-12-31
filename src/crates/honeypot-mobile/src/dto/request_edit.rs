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
    /// What the task is linked to first, the main project at the head, then what it can be linked to.
    pub links: Vec<LinkChoice>,
    /// Sent back as is: what somebody else changed meanwhile is not written over.
    pub seen: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LinkKind {
    Project,
    /// It counts for all its projects.
    Group,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LinkChoice {
    pub kind: LinkKind,
    pub id: String,
    pub name: String,
    pub linked: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct LinkRef {
    pub kind: LinkKind,
    pub id: String,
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
    /// Every project and group it is linked to from now on, the main project first. `None`: as they are.
    #[serde(default)]
    pub links: Option<Vec<LinkRef>>,
    pub seen: String,
}
