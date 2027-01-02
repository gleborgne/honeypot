//! The frames of the live event hub.

use axum::extract::ws::Utf8Bytes;
use honeypot_core::{ChatId, ProjectId, TaskId};
use jiff::Timestamp;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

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
    /// The agent of a free chat finished a paragraph of the message it is writing.
    ChatTyped {
        project: ProjectId,
        chat: ChatId,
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
    /// The points the human keeps for themselves, the review they are writing, or their remarks on
    /// the documents, changed: read `GET /tasks/{t}/private-points`, `GET /tasks/{t}/review-draft`
    /// and `GET /tasks/{t}/remarks` again.
    PrivateDraftsChanged {
        task: TaskId,
    },
    /// The human committed, pushed or merged in a place of the task: read its places again.
    PlacesChanged {
        task: TaskId,
    },
    /// What the sheet of a project shows changed without an event: read it again.
    ProjectSheetChanged {
        project: ProjectId,
    },
    /// What the human has seen changed: read `GET /visit` again.
    VisitChanged {
        mark: Timestamp,
        /// The documents or the summaries they read, and not only the pages they opened.
        read: bool,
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

/// Only interested sockets encode a live event. All of them share the same bytes.
pub(crate) struct LiveFrame {
    pub frame: Arc<Frame>,
    encoded: OnceLock<Option<Utf8Bytes>>,
}

impl LiveFrame {
    pub(super) fn new(frame: Arc<Frame>) -> Self {
        Self {
            frame,
            encoded: OnceLock::new(),
        }
    }

    pub fn text(&self) -> Option<Utf8Bytes> {
        self.encoded
            .get_or_init(|| {
                serde_json::to_string(self.frame.as_ref())
                    .ok()
                    .map(Into::into)
            })
            .clone()
    }
}

#[test]
fn live_text_is_lazy_and_shared() {
    let frame = LiveFrame::new(Arc::new(Frame::Lagged { skipped: 3 }));
    assert!(frame.encoded.get().is_none());
    let first = frame.text().unwrap();
    assert_eq!(
        first.as_str(),
        serde_json::to_string(frame.frame.as_ref()).unwrap()
    );
    for _ in 1..4 {
        assert_eq!(
            first.as_str().as_ptr(),
            frame.text().unwrap().as_str().as_ptr()
        );
    }
}
