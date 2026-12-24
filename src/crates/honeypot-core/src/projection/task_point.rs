//! The points the human adds to a task, and where the agents are with each one.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::TaskRecord;
use crate::{Actor, DocumentRecord, ExecutionId, ItemRecord, ItemSpec, ItemStatus};

/// The points as agents read and follow them: a document of the task nobody publishes, where
/// each point is an item (`task-points#30`).
pub const TASK_POINTS: &str = "task-points";

/// Longest title made from the words of a point.
const TITLE_CHARS: usize = 90;

/// A human addition, independent of the description and of any live run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskPoint {
    pub id: u64,
    pub created_at: Timestamp,
    pub text: String,
    pub review: bool,
    pub submitted: Option<ExecutionId>,
    /// What the agents did with it. An agent may handle a point that no launch sent.
    pub item: ItemRecord,
}

impl TaskPoint {
    pub fn new(id: u64, at: Timestamp, text: &str, review: bool) -> Self {
        let spec = ItemSpec {
            id: id.to_string(),
            title: title(text),
            severity: None,
        };
        Self {
            id,
            created_at: at,
            text: text.to_owned(),
            review,
            submitted: None,
            item: ItemRecord::new(&spec, at),
        }
    }

    /// Nobody works on it and no launch took it.
    pub fn is_waiting(&self) -> bool {
        self.submitted.is_none() && self.item.status == ItemStatus::Todo
    }
}

/// The first words of a point: its pictures say nothing in a line.
fn title(text: &str) -> String {
    let words = text
        .lines()
        .map(|line| line.trim().trim_start_matches(['#', '-', '*', '>']).trim())
        .find(|line| !line.is_empty() && !line.starts_with("!["));
    let words = words.unwrap_or("…");
    match words.char_indices().nth(TITLE_CHARS) {
        Some((end, _)) => format!("{}…", words[..end].trim_end()),
        None => words.to_owned(),
    }
}

impl TaskRecord {
    /// The points as a document, with its text. `None` without any point.
    pub fn points_document(&self) -> Option<(DocumentRecord, String)> {
        let first = self.points.first()?;
        let mut record = DocumentRecord::new(first.created_at, &Actor::Human);
        record.title = "Points added by the human".to_owned();
        record.version = 1;
        let mut text = String::new();
        for point in &self.points {
            text.push_str(&format!("# {}\n\n{}\n\n", point.id, point.text.trim()));
            record.updated_at = record.updated_at.max(point.item.updated_at);
            record.items.push(point.item.clone());
        }
        Some((record, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::test_util::envelopes;
    use crate::projection::{Projection, TaskState};
    use crate::{AgentRef, TaskEvent};

    fn added(text: &str) -> TaskEvent {
        TaskEvent::PointAdded {
            text: text.into(),
            review: false,
            replaces: None,
        }
    }

    #[test]
    fn a_point_is_named_after_its_first_words() {
        assert_eq!(
            title("![a](b.png)\n\n- The menu is slow\nMore"),
            "The menu is slow"
        );
        assert_eq!(title("![a](b.png)"), "…");
        assert_eq!(title(&"é".repeat(200)).chars().count(), TITLE_CHARS + 1);
    }

    #[test]
    fn agents_follow_the_points_like_the_items_of_a_document() {
        let agent = AgentRef {
            execution: "run".into(),
            agent: "dev-1".into(),
        };
        let mut events = vec![
            TaskEvent::TaskCreated {
                task: "t".into(),
                title: "Task".into(),
                projects: vec![],
                groups: vec![],
                description: String::new(),
                success_criteria: vec![],
                ticket_url: None,
                external_content: false,
            },
            added("The menu is slow"),
            added("The logo is blurred"),
        ];
        let before = TaskState::replay(&envelopes(events.clone()));
        let first = before.record.unwrap().points[0].clone();
        assert!(first.is_waiting());

        events.push(TaskEvent::ItemUpdated {
            document: TASK_POINTS.into(),
            item: first.item.id.clone(),
            status: ItemStatus::Done,
            by: Actor::Agent(agent),
            note: Some("Loaded later.".into()),
            agent: None,
        });
        let record = TaskState::replay(&envelopes(events)).record.unwrap();
        assert_eq!(record.points[0].item.status, ItemStatus::Done);
        assert!(!record.points[0].is_waiting() && record.points[1].is_waiting());
        let (document, text) = record.points_document().unwrap();
        assert_eq!((document.counts().done, document.counts().total), (1, 2));
        assert!(text.contains(&format!("# {}\n\nThe menu is slow", first.id)));
    }
}
