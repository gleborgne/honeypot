//! Documents of a task: audits, plans and reports, with the items they track.
//!
//! The text of a document is a file in the folder of the task; its journal says who wrote
//! which version and where each item stands.

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ExecutionId, PlanStep};

mod questions;
#[cfg(test)]
mod tests;
mod tries;
mod versions;

pub use questions::{AnswerRecord, QuestionRecord, SentAnswer, asks_question, same_question};
pub use tries::{TryAnswer, TryRecord};
pub(crate) use versions::Publication;
pub use versions::VersionRecord;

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

/// Does a document of this name sum up the task (`true`: `summary`) or a part of it (`false`:
/// `review-summary`)? `None`: neither.
pub fn is_summary(name: &str) -> Option<bool> {
    let start = name.strip_suffix("summary")?;
    (start.is_empty() || start.ends_with('-')).then_some(start.is_empty())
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
    /// The items that must be done before this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_for: Vec<String>,
    /// The files it plans to change: paths from the root of the repository, or globs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

impl ItemSpec {
    /// It says what it waits for or what it changes.
    pub fn plans_something(&self) -> bool {
        !(self.waits_for.is_empty() && self.files.is_empty())
    }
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
    /// The whole list, when the harness or the agent gives it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<PlanStep>,
    /// The request ended successfully.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub finished: bool,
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
            finished: false,
        })
    }

    /// Progress an agent reports: the step it starts, and the `titles` of all of them. Without
    /// `titles`, those of its report `before` stay, when they still fit.
    pub fn reported(
        current: u32,
        step: Option<String>,
        total: Option<u32>,
        titles: Vec<String>,
        before: Option<&Self>,
    ) -> Self {
        use crate::PlanStatus as S;
        let before = before.filter(|b| !b.finished);
        let titles = if titles.is_empty() {
            before
                .filter(|b| {
                    let known = b.steps.len();
                    current as usize <= known
                        && total.is_none_or(|total| total as usize == known)
                        && b.steps.iter().any(|s| s.status != S::Completed)
                })
                .map(|b| b.steps.iter().map(|s| s.title.clone()).collect())
                .unwrap_or_default()
        } else {
            titles
        };
        let at = (current as usize).saturating_sub(1);
        let steps: Vec<PlanStep> = titles
            .into_iter()
            .enumerate()
            .map(|(n, title)| PlanStep {
                result: before
                    .and_then(|b| find_step(&b.steps, n, &title).map(|i| &b.steps[i]))
                    .and_then(|s| s.result.clone()),
                title,
                status: match n.cmp(&at) {
                    std::cmp::Ordering::Less => S::Completed,
                    std::cmp::Ordering::Equal => S::InProgress,
                    std::cmp::Ordering::Greater => S::Pending,
                },
            })
            .collect();
        Self {
            current,
            step: step.or_else(|| steps.get(at).map(|s| s.title.clone())),
            total: total.or((!steps.is_empty()).then_some(steps.len() as u32)),
            steps,
            finished: false,
        }
    }

    /// Gives the result of the step we just left, or of the current step if it is repeated.
    /// The current plan must still contain that named step.
    pub fn record_result(&mut self, before: Option<&Self>, result: String) -> bool {
        let previous = before.filter(|b| !b.finished && b.current < self.current);
        let index = previous
            .map_or(self.current, |b| b.current)
            .saturating_sub(1) as usize;
        let target = match previous.and_then(|b| b.steps.get(index)) {
            Some(step) => find_step(&self.steps, index, &step.title),
            None => Some(index),
        };
        let Some(step) = target.and_then(|i| self.steps.get_mut(i)) else {
            return false;
        };
        step.result = Some(result);
        true
    }

    pub fn finish(&mut self) {
        self.finished = true;
        self.current = self.total.unwrap_or(self.current);
        self.step = None;
        for step in &mut self.steps {
            step.status = crate::PlanStatus::Completed;
        }
    }
}

fn find_step(steps: &[PlanStep], at: usize, title: &str) -> Option<usize> {
    if steps.get(at).is_some_and(|step| step.title == title) {
        return Some(at);
    }
    let mut matching = steps.iter().enumerate().filter(|(_, s)| s.title == title);
    let (index, _) = matching.next()?;
    matching.next().is_none().then_some(index)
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
    /// How many of them came after its first version. A version that keeps none of the items
    /// before it is another plan: it starts at 0 again.
    #[serde(default)]
    pub added: u32,
    /// Oldest first.
    #[serde(default)]
    pub versions: Vec<VersionRecord>,
    /// What it asks the human, and what they answered.
    #[serde(default)]
    pub questions: Vec<QuestionRecord>,
    /// What it asks the human to try, and what they saw.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tries: Vec<TryRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemRecord {
    pub id: String,
    /// Other ids that name it: those a point of the human got when it was edited.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    /// See [`ItemSpec::waits_for`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waits_for: Vec<String>,
    /// See [`ItemSpec::files`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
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
    pub(crate) fn new(spec: &ItemSpec, at: Timestamp) -> Self {
        Self {
            id: spec.id.clone(),
            aliases: Vec::new(),
            title: spec.title.clone(),
            severity: spec.severity.clone(),
            waits_for: spec.waits_for.clone(),
            files: spec.files.clone(),
            status: ItemStatus::Todo,
            agent: None,
            done_by: None,
            log: Vec::new(),
            updated_at: at,
        }
    }

    /// Whether `id` names it, whatever the case.
    pub fn is(&self, id: &str) -> bool {
        self.id.eq_ignore_ascii_case(id) || self.aliases.iter().any(|a| a.eq_ignore_ascii_case(id))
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
            added: 0,
            versions: Vec::new(),
            questions: Vec::new(),
            tries: Vec::new(),
        }
    }

    /// Adds and renames items. An item the new version leaves out stays: it was promised.
    pub(crate) fn declare(&mut self, at: Timestamp, items: &[ItemSpec]) {
        let known = |spec: &&ItemSpec| self.items.iter().any(|i| i.id == spec.id);
        let kept = items.iter().filter(known).count();
        if kept > 0 {
            self.added += (items.len() - kept) as u32;
        } else if !items.is_empty() {
            self.added = 0;
        }
        for spec in items {
            match self.items.iter_mut().find(|i| i.id == spec.id) {
                Some(item) => {
                    item.title.clone_from(&spec.title);
                    if spec.severity.is_some() {
                        item.severity.clone_from(&spec.severity);
                    }
                    // A version that says nothing of them keeps what was said.
                    if spec.plans_something() {
                        item.waits_for.clone_from(&spec.waits_for);
                        item.files.clone_from(&spec.files);
                    }
                }
                None => self.items.push(ItemRecord::new(spec, at)),
            }
        }
    }

    pub fn item(&self, id: &str) -> Option<&ItemRecord> {
        self.items.iter().find(|i| i.id == id)
    }

    /// The id its document gives to the item `id` names; `id` itself when it names none.
    pub fn item_id<'a>(&'a self, id: &'a str) -> &'a str {
        let id = id.trim();
        let found = self.items.iter().find(|i| i.is(id));
        found.map_or(id, |i| i.id.as_str())
    }

    pub(crate) fn item_mut(&mut self, id: &str) -> Option<&mut ItemRecord> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    pub fn counts(&self) -> ItemCounts {
        ItemCounts::of(&self.items)
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;
    use crate::PlanStatus;

    #[test]
    fn progress_follows_the_to_do_list() {
        let steps = |statuses: &[PlanStatus]| -> Vec<PlanStep> {
            statuses
                .iter()
                .zip(1..)
                .map(|(status, n)| PlanStep {
                    result: None,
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
    fn a_report_names_its_steps_once() {
        use PlanStatus::{Completed, InProgress, Pending};
        let titles = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
        let first = Progress::reported(1, None, None, titles(&["Read", "Write", "Test"]), None);
        assert_eq!(
            (first.total, first.step.as_deref()),
            (Some(3), Some("Read"))
        );
        let next = Progress::reported(2, None, None, Vec::new(), Some(&first));
        let statuses: Vec<_> = next.steps.iter().map(|s| s.status).collect();
        assert_eq!(statuses, [Completed, InProgress, Pending]);
        assert_eq!((next.total, next.step.as_deref()), (Some(3), Some("Write")));
        // Another plan, without its titles: the old ones would be wrong.
        let other = Progress::reported(2, None, Some(5), Vec::new(), Some(&next));
        assert_eq!((other.steps.len(), other.total), (0, Some(5)));
        let past = Progress::reported(4, None, None, Vec::new(), Some(&next));
        assert_eq!((past.steps.len(), past.total), (0, None));
    }

    #[test]
    fn results_follow_named_steps_when_the_plan_changes() {
        let report = |current, names: &[&str], before| {
            let titles = names.iter().map(|name| (*name).to_owned()).collect();
            Progress::reported(current, None, None, titles, before)
        };
        let plan = report(1, &["Read", "Write", "Check"], None);
        let mut next = report(2, &[], Some(&plan));
        assert!(next.record_result(Some(&plan), "Found the cause.".into()));
        let mut revised = report(3, &["Write", "Read", "Check"], Some(&next));
        assert!(revised.record_result(Some(&next), "Fixed the bug.".into()));
        assert_eq!(revised.steps[0].result.as_deref(), Some("Fixed the bug."));
        assert_eq!(revised.steps[1].result.as_deref(), Some("Found the cause."));
        let mut unnamed = Progress::reported(1, None, Some(2), vec![], None);
        assert!(!unnamed.record_result(None, "No row for this result.".into()));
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
