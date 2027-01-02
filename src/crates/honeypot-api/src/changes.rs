//! What a live change touches: the compact frames of `GET /events` say it, and the clients read
//! again only that.

use honeypot_core::{ExecutionId, ProjectId, TaskId};
use serde::{Deserialize, Serialize};

/// A change, as a client that keeps what it read needs it. Without a topic it knows, anything may
/// have changed: what an older service sends reads that way.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskId>,
    /// The run it happened in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<Topic>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Topic {
    /// What the agents say, call and are doing.
    Talk,
    /// The paragraphs of a message an agent is still writing: only its own page shows them.
    Typed,
    /// Anything else in a task or its runs: status, requests, documents, points, settings.
    Work,
    /// The files of a task, or the Git state of its folders.
    Files,
    /// What the card of a task shows: files counted, the sentence of the concierge.
    Glance,
    /// What the human keeps for themselves: notes, drafts, remarks.
    Private,
    /// What waits for the human, when only time made it so.
    Alerts,
    /// When the human last came, and the pages they opened.
    Visit,
    /// The documents and summaries the human read.
    Read,
    /// The accounts of the harnesses, their sign-in and what is left of them.
    Accounts,
    /// The free chats.
    Chats,
    Concierge,
    /// The sheet of a project.
    Sheet,
    /// The root folder, the projects, or more than one can say: everything.
    Everything,
    /// A topic of a newer service.
    #[serde(other)]
    Unknown,
}

impl Change {
    pub fn of(topics: &[Topic]) -> Self {
        Self {
            topics: topics.to_vec(),
            ..Self::default()
        }
    }

    pub fn in_task(task: TaskId, topics: &[Topic]) -> Self {
        Self {
            task: Some(task),
            ..Self::of(topics)
        }
    }

    /// Nothing that was read before can be trusted.
    pub fn is_everything(&self) -> bool {
        self.topics.is_empty()
            || (self.topics.iter()).any(|t| matches!(t, Topic::Everything | Topic::Unknown))
    }

    pub fn has(&self, topic: Topic) -> bool {
        self.topics.contains(&topic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_or_a_newer_service_means_everything() {
        let read = |text: &str| serde_json::from_str::<Change>(text).unwrap();
        assert!(read(r#"{"type":"changed","task":null}"#).is_everything());
        assert!(read(r#"{"type":"changed","task":"t1"}"#).is_everything());
        assert!(read(r#"{"task":"t1","topics":["talk","weather"]}"#).is_everything());
        let talk = read(r#"{"task":"t1","topics":["talk"]}"#);
        assert!(!talk.is_everything());
        assert_eq!(talk, Change::in_task("t1".into(), &[Topic::Talk]));
    }
}
