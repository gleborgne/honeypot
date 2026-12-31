//! When a task starts by itself, and what it waits for.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// `GET /api/tasks/{id}/plan`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PlanView {
    pub title: String,
    /// "Planned start: tomorrow 9:00". `None`: it does not start by itself.
    pub planned: Option<String>,
    /// The same, as an instant: the page fills its field with it.
    pub planned_at: Option<String>,
    /// What must end before it starts.
    pub waits_for: Vec<PlanTask>,
    /// The other tasks it can wait for, the ones of its project first.
    pub others: Vec<PlanTask>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PlanTask {
    pub id: String,
    pub title: String,
    /// Its project.
    pub project: Option<String>,
}

/// `POST /api/tasks/{id}/plan`: starts the task later. Same refusals as [`super::StartBody`].
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct PlanBody {
    /// An instant ("2026-12-02T08:00:00Z"): the phone may be in another time zone than the PC.
    /// In the past: 400 `past_date`.
    pub at: String,
    pub runner: String,
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub confirmed: bool,
}

/// `POST /api/tasks/{id}/waits`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct WaitsBody {
    /// The task to wait for.
    pub on: String,
    pub wait: bool,
}
