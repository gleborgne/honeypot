//! Documents of a task: audits, plans and reports, with the items they track.
//!
//! The text of a document is a file in the folder of the task; its journal says who wrote
//! which version and where each item stands.

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ExecutionId, PlanStep};

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    Audit,
    /// What will be done: its items give the progress of the task.
    Plan,
    Report,
    #[default]
    Other,
}

/// Where a tracked item stands: `todo → doing → done → verified`, or `dropped`.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    #[default]
    Todo,
    Doing,
    /// Handled, according to the agent that did it.
    Done,
    /// Checked by somebody else.
    Verified,
    /// Will not be done, for a stated reason.
    Dropped,
}

impl ItemStatus {
    /// Nobody has to work on it any more.
    pub fn is_handled(self) -> bool {
        matches!(self, Self::Done | Self::Verified | Self::Dropped)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Doing => "doing",
            Self::Done => "done",
            Self::Verified => "verified",
            Self::Dropped => "dropped",
        }
    }
}

/// An agent of the task. Running ids (`dev-3`) are unique in their run only.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct AgentRef {
    pub execution: ExecutionId,
    pub agent: String,
}

/// Who did something in a task.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Actor {
    #[default]
    Human,
    Agent(AgentRef),
    /// The concierge of the task.
    Concierge,
}

impl Actor {
    pub fn agent(&self) -> Option<&AgentRef> {
        match self {
            Self::Human | Self::Concierge => None,
            Self::Agent(agent) => Some(agent),
        }
    }

    pub fn is_human(&self) -> bool {
        *self == Self::Human
    }
}

/// An item as its document declares it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSpec {
    /// Unique in the document (`F1`).
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
}

/// Where an agent is in its own work. Says nothing about the task as a whole.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    /// Number of the current step, starting at 1.
    pub current: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// `None`: the agent does not know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
    /// The whole list, when the harness gives it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<PlanStep>,
}

impl Progress {
    /// Progress read from the to-do list of a harness; `None` for an empty list.
    pub fn of_steps(steps: Vec<PlanStep>) -> Option<Self> {
        use crate::PlanStatus as S;
        let total = steps.len();
        let current = steps
            .iter()
            .position(|s| s.status == S::InProgress)
            .or_else(|| steps.iter().position(|s| s.status == S::Pending))
            .unwrap_or(total.checked_sub(1)?);
        Some(Self {
            current: current as u32 + 1,
            step: Some(steps[current].title.clone()),
            total: Some(total as u32),
            steps,
        })
    }
}

/// A document, as last journaled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentRecord {
    pub kind: DocumentKind,
    pub title: String,
    pub summary: String,
    /// Version of the text, starting at 1.
    pub version: u32,
    /// Who published it first.
    pub author: Actor,
    pub updated_by: Actor,
    pub created_at: Timestamp,
    /// Time of the last version of the text.
    pub updated_at: Timestamp,
    /// In the order the document declared them.
    pub items: Vec<ItemRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemRecord {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    pub status: ItemStatus,
    /// The agent in charge.
    pub agent: Option<AgentRef>,
    /// Who said it was done: cannot verify it.
    pub done_by: Option<Actor>,
    /// Everything said about it, oldest first.
    pub log: Vec<ItemEntry>,
    pub updated_at: Timestamp,
}

/// A status change, a comment, or both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemEntry {
    pub at: Timestamp,
    pub by: Actor,
    /// The new status; `None` for a comment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ItemStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl ItemRecord {
    fn new(spec: &ItemSpec, at: Timestamp) -> Self {
        Self {
            id: spec.id.clone(),
            title: spec.title.clone(),
            severity: spec.severity.clone(),
            status: ItemStatus::Todo,
            agent: None,
            done_by: None,
            log: Vec::new(),
            updated_at: at,
        }
    }

    pub(crate) fn update(
        &mut self,
        at: Timestamp,
        by: &Actor,
        status: ItemStatus,
        note: Option<&String>,
        agent: Option<&AgentRef>,
    ) {
        match status {
            ItemStatus::Done => self.done_by = Some(by.clone()),
            ItemStatus::Todo | ItemStatus::Doing => self.done_by = None,
            ItemStatus::Verified | ItemStatus::Dropped => {}
        }
        if let Some(agent) = agent {
            self.agent = Some(agent.clone());
        }
        self.status = status;
        self.log.push(ItemEntry {
            at,
            by: by.clone(),
            status: Some(status),
            text: note.cloned(),
        });
        self.updated_at = at;
    }

    pub(crate) fn comment(&mut self, at: Timestamp, by: &Actor, text: &str) {
        self.log.push(ItemEntry {
            at,
            by: by.clone(),
            status: None,
            text: Some(text.to_owned()),
        });
        self.updated_at = at;
    }
}

/// How many items are in each state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemCounts {
    pub total: usize,
    pub todo: usize,
    pub doing: usize,
    pub done: usize,
    pub verified: usize,
    pub dropped: usize,
}

impl ItemCounts {
    pub fn of<'a>(items: impl IntoIterator<Item = &'a ItemRecord>) -> Self {
        let mut counts = Self::default();
        for item in items {
            counts.total += 1;
            *match item.status {
                ItemStatus::Todo => &mut counts.todo,
                ItemStatus::Doing => &mut counts.doing,
                ItemStatus::Done => &mut counts.done,
                ItemStatus::Verified => &mut counts.verified,
                ItemStatus::Dropped => &mut counts.dropped,
            } += 1;
        }
        counts
    }

    pub fn handled(&self) -> usize {
        self.done + self.verified + self.dropped
    }
}

impl DocumentRecord {
    /// The first version.
    pub(crate) fn new(at: Timestamp, by: &Actor) -> Self {
        Self {
            kind: DocumentKind::Other,
            title: String::new(),
            summary: String::new(),
            version: 0,
            author: by.clone(),
            updated_by: by.clone(),
            created_at: at,
            updated_at: at,
            items: Vec::new(),
        }
    }

    /// Adds and renames items. An item the new version leaves out stays: it was promised.
    pub(crate) fn declare(&mut self, at: Timestamp, items: &[ItemSpec]) {
        for spec in items {
            match self.items.iter_mut().find(|i| i.id == spec.id) {
                Some(item) => {
                    item.title.clone_from(&spec.title);
                    if spec.severity.is_some() {
                        item.severity.clone_from(&spec.severity);
                    }
                }
                None => self.items.push(ItemRecord::new(spec, at)),
            }
        }
    }

    pub fn item(&self, id: &str) -> Option<&ItemRecord> {
        self.items.iter().find(|i| i.id == id)
    }

    pub(crate) fn item_mut(&mut self, id: &str) -> Option<&mut ItemRecord> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    pub fn counts(&self) -> ItemCounts {
        ItemCounts::of(&self.items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PlanStatus;

    #[test]
    fn progress_follows_the_to_do_list() {
        let steps = |statuses: &[PlanStatus]| -> Vec<PlanStep> {
            statuses
                .iter()
                .zip(1..)
                .map(|(status, n)| PlanStep {
                    title: format!("step {n}"),
                    status: *status,
                })
                .collect()
        };
        use PlanStatus::{Completed, InProgress, Pending};
        let at = |statuses: &[PlanStatus]| {
            let p = Progress::of_steps(steps(statuses)).unwrap();
            (p.current, p.total.unwrap())
        };
        assert_eq!(at(&[Completed, InProgress, Pending]), (2, 3));
        assert_eq!(at(&[Completed, Completed, Pending]), (3, 3));
        assert_eq!(at(&[Completed, Completed]), (2, 2));
        assert_eq!(Progress::of_steps(Vec::new()), None);
    }

    #[test]
    fn an_actor_is_one_flat_object() {
        let actor = Actor::Agent(AgentRef {
            execution: "e1".into(),
            agent: "dev-1".into(),
        });
        let json = serde_json::to_value(&actor).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"by": "agent", "execution": "e1", "agent": "dev-1"})
        );
        assert_eq!(serde_json::from_value::<Actor>(json).unwrap(), actor);
    }
}
