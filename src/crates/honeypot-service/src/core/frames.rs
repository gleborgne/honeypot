//! The frames of the live event hub.

use honeypot_core::{ChatId, ProjectId, TaskId};
use jiff::Timestamp;
use serde::Serialize;
use std::path::PathBuf;

/// Frames the service itself publishes on the WebSocket, next to the engine events.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Frame {
    Hello {
        version: &'static str,
    },
    ProjectEvent {
        project: ProjectId,
        envelope: serde_json::Value,
    },
    /// A durable event of a task journal.
    TaskEvent {
        task: TaskId,
        /// Projects linked to the task.
        projects: Vec<ProjectId>,
        envelope: serde_json::Value,
    },
    /// The task and its folder are gone.
    TaskDeleted {
        task: TaskId,
        projects: Vec<ProjectId>,
    },
    GlobalEvent {
        envelope: serde_json::Value,
    },
    /// A durable event of a free chat journal (§9).
    ChatEvent {
        project: ProjectId,
        chat: ChatId,
        envelope: serde_json::Value,
    },
    CatalogReloaded {
        errors: usize,
        warnings: usize,
    },
    /// The app wrote a file of the root folder (`api::config`). Sent after the reload.
    ConfigChanged {
        /// `project`, `prompt`, `agent` or `orchestration`.
        kind: &'static str,
        /// Agent or orchestration name, or project key.
        name: String,
        /// Project the file lives in (`None` = root level).
        project: Option<String>,
        path: PathBuf,
        /// `false` when the file was deleted.
        exists: bool,
    },
    /// The stall alerts shown in the inbox, or its overdue decisions, changed (spec §17).
    /// Checked periodically, since the rules depend on time.
    StallAlertsChanged {
        /// Ids of the visible alerts.
        alerts: Vec<String>,
        /// Requests of the overdue decisions.
        overdue: Vec<String>,
    },
    /// The concierge's status, today's wake-ups or its last digest changed (spec §17):
    /// read `GET /concierge` again.
    ConciergeChanged,
    /// The human now has questions the concierge of the task was looking at.
    QuestionsReleased {
        task: TaskId,
    },
    /// The human noted something for themselves, or took it back: read
    /// `GET /tasks/{t}/private-notes` again.
    PrivateNotesChanged {
        task: TaskId,
    },
    /// The points the human keeps for themselves, or the review they are writing, changed: read
    /// `GET /tasks/{t}/private-points` and `GET /tasks/{t}/review-draft` again.
    PrivateDraftsChanged {
        task: TaskId,
    },
    /// The human committed, pushed or merged in a place of the task: read its places again.
    PlacesChanged {
        task: TaskId,
    },
    /// What the human has seen changed: read `GET /visit` again.
    VisitChanged {
        mark: Timestamp,
    },
    /// What the glance of the task shows changed without an event: its files were counted.
    TaskGlanceChanged {
        task: TaskId,
    },
    /// The sign-in of a harness, or the agents that wait for it, changed: read
    /// `GET /harnesses/claude/sign-in` again.
    SignInChanged,
    /// The accounts of the harnesses, or what is left of them, changed: read `GET /accounts`
    /// again.
    AccountsChanged,
    /// The subscriber was too slow: deltas were dropped, catch up from the journals.
    Lagged {
        skipped: u64,
    },
}
