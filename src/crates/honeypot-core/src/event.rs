//! Journal events (spec §3, "Event journal").
//!
//! One JSONL line = one [`EventEnvelope`]. The envelope carries the schema version `v`,
//! a sequence number and a timestamp. The content depends on the journal:
//! [`GlobalEvent`], [`ProjectEvent`] ou [`ExecutionEvent`].
//!
//! Atomicity rule: one event = one line in a single file.

use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{ChatId, ExecutionId, HarnessKind, ProjectId, StepId, StepState, TaskId};

/// Envelope shared by all journal lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventEnvelope<E> {
    /// Schema version of `event` at write time.
    pub v: u32,
    /// Sequence number within the file, starting at 1.
    pub seq: u64,
    pub ts: Timestamp,
    pub event: E,
}

/// Contract of a storable event type.
///
/// `upgrade` converts an old format (raw JSON) to the current format.
/// This way a new HoneyPot version can always read old journals.
pub trait EventPayload: Serialize + DeserializeOwned {
    /// Current schema version of this event type.
    const SCHEMA_VERSION: u32;

    /// Converts an event written in version `from` to the current version.
    /// Default: no known conversion, only the current version is accepted.
    fn upgrade(from: u32, raw: serde_json::Value) -> Result<serde_json::Value, UpgradeError> {
        if from == Self::SCHEMA_VERSION {
            Ok(raw)
        } else {
            Err(UpgradeError::Unsupported {
                found: from,
                current: Self::SCHEMA_VERSION,
            })
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UpgradeError {
    #[error("unsupported schema version {found} (current version: {current})")]
    Unsupported { found: u32, current: u32 },
}

/// Global journal, minimal: whatever does not depend on any project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GlobalEvent {
    ProjectAdded {
        project: ProjectId,
        home_dir: PathBuf,
    },
    ProjectRemoved {
        project: ProjectId,
    },
    QuotaExhausted {
        harness: HarnessKind,
        account: Option<String>,
        /// Reset time announced by the harness, if known.
        resets_at: Option<Timestamp>,
    },
    QuotaRestored {
        harness: HarnessKind,
        account: Option<String>,
    },
}

impl EventPayload for GlobalEvent {
    const SCHEMA_VERSION: u32 = 1;
}

/// Project journal: tasks and chats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProjectEvent {
    TaskCreated {
        task: TaskId,
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        success_criteria: Vec<String>,
        /// Link to a GitHub / Azure DevOps ticket pasted by hand.
        #[serde(default)]
        ticket_url: Option<String>,
        /// Task created from external content (prompt injection risk, §5).
        #[serde(default)]
        external_content: bool,
    },
    TaskUpdated {
        task: TaskId,
        title: Option<String>,
        description: Option<String>,
        success_criteria: Option<Vec<String>>,
    },
    ExecutionCreated {
        task: TaskId,
        execution: ExecutionId,
        orchestration: String,
    },
    ChatCreated {
        chat: ChatId,
        harness: HarnessKind,
        model: Option<String>,
    },
}

impl EventPayload for ProjectEvent {
    const SCHEMA_VERSION: u32 = 1;
}

/// Execution journal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExecutionEvent {
    /// First event: the **frozen** config (resolved orchestration, agents, permissions).
    Started {
        task: TaskId,
        resolved_config: serde_json::Value,
    },
    StepStateChanged {
        step: StepId,
        state: StepState,
        #[serde(default)]
        reason: Option<String>,
    },
    /// Complete agent message, at end of turn (streaming deltas are not stored).
    AgentMessage {
        step: StepId,
        agent: String,
        text: String,
    },
    ToolCall {
        step: StepId,
        agent: String,
        tool: String,
        input: serde_json::Value,
    },
    ArtifactWritten {
        step: StepId,
        name: String,
    },
    Checkpoint {
        step: StepId,
        repo: String,
        git_ref: String,
    },
}

impl EventPayload for ExecutionEvent {
    const SCHEMA_VERSION: u32 = 1;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_roundtrip() {
        let env = EventEnvelope {
            v: ProjectEvent::SCHEMA_VERSION,
            seq: 1,
            ts: Timestamp::UNIX_EPOCH,
            event: ProjectEvent::TaskCreated {
                task: TaskId::from("t1"),
                title: "Add login".into(),
                description: String::new(),
                success_criteria: vec!["Tests pass".into()],
                ticket_url: None,
                external_content: false,
            },
        };
        let line = serde_json::to_string(&env).unwrap();
        assert!(line.contains(r#""type":"task_created""#));
        let back: EventEnvelope<ProjectEvent> = serde_json::from_str(&line).unwrap();
        assert_eq!(back, env);
    }
}
