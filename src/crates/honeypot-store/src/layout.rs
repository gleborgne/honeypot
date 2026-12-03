//! Layout of the application's data folder.
//!
//! ```text
//! <app data>/
//!   global/events.jsonl
//!   global/snapshots/
//!   projects/<project>/
//!     events.jsonl
//!     executions/<id>/events.jsonl
//!     executions/<id>/artifacts/
//!     executions/<id>/snapshots/
//!     chats/<id>/events.jsonl
//!     snapshots/
//!   sessions/                 ← ephemeral agent session directories
//! ```
//!
//! This folder is **never** the root folder (risk of corruption under OneDrive).

use std::path::{Path, PathBuf};

use honeypot_core::{ChatId, ExecutionId, ProjectId, TaskId};

/// Environment variable that overrides the default data folder.
pub const DATA_DIR_ENV: &str = "HONEYPOT_DATA_DIR";

const EVENTS_FILE: &str = "events.jsonl";
/// Folder of the images attached to human messages (next to a journal).
const ATTACHMENTS_DIR: &str = "attachments";

#[derive(Debug, Clone)]
pub struct DataLayout {
    root: PathBuf,
}

impl DataLayout {
    /// A relative `root` is made absolute (against the current directory): on Windows,
    /// only absolute paths get the `\\?\` form that lifts the 260-character limit of
    /// the file APIs, and worktrees make paths under the data folder long.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let root = std::path::absolute(&root).unwrap_or(root);
        Self { root }
    }

    /// Default folder: `$HONEYPOT_DATA_DIR`, otherwise `%LOCALAPPDATA%\HoneyPot`
    /// (Windows), `~/.local/share/HoneyPot` (Linux), `~/Library/Application Support/HoneyPot` (macOS).
    pub fn default_location() -> Option<Self> {
        if let Some(dir) = std::env::var_os(DATA_DIR_ENV) {
            return Some(Self::new(dir));
        }
        dirs::data_local_dir().map(|d| Self::new(d.join("HoneyPot")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn global_dir(&self) -> PathBuf {
        self.root.join("global")
    }

    pub fn global_events(&self) -> PathBuf {
        self.global_dir().join(EVENTS_FILE)
    }

    pub fn global_snapshots(&self) -> PathBuf {
        self.global_dir().join("snapshots")
    }

    pub fn project_dir(&self, project: &ProjectId) -> PathBuf {
        self.root.join("projects").join(project.as_str())
    }

    pub fn project_events(&self, project: &ProjectId) -> PathBuf {
        self.project_dir(project).join(EVENTS_FILE)
    }

    pub fn project_snapshots(&self, project: &ProjectId) -> PathBuf {
        self.project_dir(project).join("snapshots")
    }

    pub fn execution_dir(&self, project: &ProjectId, execution: &ExecutionId) -> PathBuf {
        self.project_dir(project)
            .join("executions")
            .join(execution.as_str())
    }

    pub fn execution_events(&self, project: &ProjectId, execution: &ExecutionId) -> PathBuf {
        self.execution_dir(project, execution).join(EVENTS_FILE)
    }

    /// Snapshots of the execution state (sequence numbers are per journal, so each
    /// journal has its own snapshots folder).
    pub fn execution_snapshots(&self, project: &ProjectId, execution: &ExecutionId) -> PathBuf {
        self.execution_dir(project, execution).join("snapshots")
    }

    pub fn execution_artifacts(&self, project: &ProjectId, execution: &ExecutionId) -> PathBuf {
        self.execution_dir(project, execution).join("artifacts")
    }

    pub fn chat_events(&self, project: &ProjectId, chat: &ChatId) -> PathBuf {
        self.chat_dir(project, chat).join(EVENTS_FILE)
    }

    /// Folder of a free chat (§9): `projects/<p>/chats/<id>/`.
    pub fn chat_dir(&self, project: &ProjectId, chat: &ChatId) -> PathBuf {
        self.project_dir(project).join("chats").join(chat.as_str())
    }

    /// Images attached to the human messages of an execution (§6 "Mode chat").
    pub fn execution_attachments(&self, project: &ProjectId, execution: &ExecutionId) -> PathBuf {
        self.execution_dir(project, execution).join(ATTACHMENTS_DIR)
    }

    /// Images pasted into the description of a task (`projects/<p>/tasks/<t>/attachments/`).
    pub fn task_attachments(&self, project: &ProjectId, task: &TaskId) -> PathBuf {
        self.project_dir(project)
            .join("tasks")
            .join(task.as_str())
            .join(ATTACHMENTS_DIR)
    }

    /// Images attached to the human messages of a free chat.
    pub fn chat_attachments(&self, project: &ProjectId, chat: &ChatId) -> PathBuf {
        self.chat_dir(project, chat).join(ATTACHMENTS_DIR)
    }

    /// Root of the agents' ephemeral session directories (§4).
    pub fn sessions_dir(&self) -> PathBuf {
        self.root.join("sessions")
    }

    /// The concierge's live state (§17): its journal, its notebook, its sessions.
    pub fn concierge_dir(&self) -> PathBuf {
        self.root.join("concierge")
    }

    /// The concierge journal (`ConciergeEvent`s).
    pub fn concierge_events(&self) -> PathBuf {
        self.concierge_dir().join(EVENTS_FILE)
    }

    /// The concierge's notebook, rewritten whole by the concierge itself.
    pub fn concierge_notebook(&self) -> PathBuf {
        self.concierge_dir().join("notebook.md")
    }

    /// Ephemeral session folders of the concierge's wake-ups (removed afterwards).
    pub fn concierge_sessions(&self) -> PathBuf {
        self.concierge_dir().join("sessions")
    }

    /// File holding the local API access token (§12).
    pub fn api_token_file(&self) -> PathBuf {
        self.root.join("api-token")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_root_becomes_absolute() {
        let layout = DataLayout::new("rel-data");
        assert!(layout.root().is_absolute());
        assert!(layout.root().ends_with("rel-data"));
    }
}
