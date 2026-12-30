//! What the human does to a task from its menu: its run, and its place on the Board.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ControlKind {
    Pause,
    Resume,
    Cancel,
    /// Closes the task itself, once its run is over.
    Close,
    /// `Cancel`, then `Close`.
    EndAndClose,
}

/// `POST /api/tasks/{id}/control`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ControlBody {
    pub action: ControlKind,
    /// `TaskView::execution`. Another run is there now, or none is named: 409 `state_changed`.
    #[serde(default)]
    pub execution: Option<String>,
    /// The human said yes to the end of the run, or of the task. Needed for all but
    /// `pause` and `resume`.
    #[serde(default)]
    pub confirmed: bool,
}

/// Where the task can be put, by the rules of the rows of the PC.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ShelfView {
    /// How long it can be put aside. Empty: it cannot.
    pub snooze: Vec<SnoozeChoice>,
    /// It is put aside, and can come back now.
    pub can_wake: bool,
    pub can_pin: bool,
    pub can_unpin: bool,
    /// It is closed. Nothing starts when it is reopened.
    pub can_reopen: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SnoozeChoice {
    pub hours: u32,
    /// "4 hours".
    pub label: String,
    /// When it comes back: "today 18:40".
    pub back: String,
}

/// `POST /api/tasks/{id}/snooze`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct SnoozeBody {
    /// One of [`ShelfView::snooze`]; `null` takes the task back.
    pub hours: Option<u32>,
}

/// `POST /api/tasks/{id}/pin`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct PinBody {
    pub on: bool,
}

/// `POST /api/tasks/{id}/close`: one task of "Close all". Without a yes: 409
/// `confirmation_required`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CloseBody {
    #[serde(default)]
    pub confirmed: bool,
}

/// A project the Board can be reduced to: `GET /api/board?project=<id>`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct BoardProject {
    pub id: String,
    pub name: String,
    /// "6 tasks in progress", "No task in progress".
    pub detail: String,
}
