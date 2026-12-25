//! The points the human adds to a task, and where the agents are with each one.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{BeforeSending, PointRound, PointUndo, TaskRecord, TaskState};
use crate::agent_review::RemarkRef;
use crate::{
    Actor, DocumentRecord, ExecutionId, ItemRecord, ItemSpec, ItemStatus, PointChange,
    PointChanged, PointPlace, PointPromise, PointsPromised, TaskId,
};

/// The points as agents read and follow them: a document of the task nobody publishes, where
/// each point is an item (`task-points#30`).
pub const TASK_POINTS: &str = "task-points";

/// Longest title made from the words of a point.
const TITLE_CHARS: usize = 90;

/// A human addition, independent of the description and of any live run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskPoint {
    /// The number of its first event. The numbers of its edits are in `item.aliases`: agents
    /// and screens may still name it by one of them.
    pub id: u64,
    /// What the human calls it, from 1. It keeps it for life: the order, the points handled and
    /// the ones withdrawn change nothing to it.
    #[serde(default)]
    pub number: u32,
    pub created_at: Timestamp,
    pub text: String,
    pub review: bool,
    /// The run of its last sending, until the human asks for it again.
    pub submitted: Option<ExecutionId>,
    /// What the agents did with it. An agent may handle a point that no launch sent.
    pub item: ItemRecord,
    /// What the human was looking at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PointPlace>,
    /// It leaves by itself at a later moment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promised: Option<PointPromise>,
    /// Oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<PointRound>,
    /// The task that took it: it is dropped here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<TaskId>,
    /// Its id in the task this one follows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub came_from: Option<u64>,
    /// The remark of a reviewer it was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remark: Option<RemarkRef>,
    /// What the human may still undo, latest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undo: Vec<PointUndo>,
    /// While its last sending is not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<BeforeSending>,
}

/// A point the human took back before anything read it. Kept only to give it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WithdrawnPoint {
    pub point: TaskPoint,
    /// How many points were before it.
    pub index: usize,
}

impl TaskPoint {
    pub fn new(id: u64, at: Timestamp, text: &str, review: bool) -> Self {
        let spec = ItemSpec {
            id: id.to_string(),
            title: title(text),
            severity: None,
            waits_for: Vec::new(),
            files: Vec::new(),
        };
        Self {
            id,
            number: 0,
            created_at: at,
            text: text.to_owned(),
            review,
            submitted: None,
            item: ItemRecord::new(&spec, at),
            place: None,
            // One written for the review leaves with it, without being chosen again.
            promised: review.then_some(PointPromise::Review),
            rounds: Vec::new(),
            moved_to: None,
            came_from: None,
            remark: None,
            undo: Vec::new(),
            before: None,
        }
    }

    /// A new text, written by the event `seq`. What was said about the point stays.
    pub fn edit(&mut self, seq: u64, at: Timestamp, text: &str, review: bool) {
        self.item.title = title(text);
        self.item.updated_at = at;
        self.item.aliases.push(seq.to_string());
        text.clone_into(&mut self.text);
        if review != self.review && self.is_waiting() {
            // The promise a new point has from its mark. Any other one is of its own.
            self.promised = match review {
                true => Some(PointPromise::Review),
                false => self.promised.filter(|p| *p != PointPromise::Review),
            };
        }
        self.review = review;
    }

    /// Whether `id` names it: its own, or one an edit gave it.
    pub fn is(&self, id: u64) -> bool {
        self.id == id || self.item.is(&id.to_string())
    }

    /// Nobody works on it and no sending took it. Says nothing of a point whose agent stopped:
    /// see [`super::point_state`].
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
    /// A point the human withdrew comes back where it was.
    fn give_back(&mut self, id: u64) {
        let Some(at) = self.withdrawn.iter().position(|w| w.point.is(id)) else {
            return;
        };
        let WithdrawnPoint { point, index } = self.withdrawn.remove(at);
        self.points.insert(index.min(self.points.len()), point);
    }

    /// The point `id` names, by any of its ids.
    pub fn point(&self, id: u64) -> Option<&TaskPoint> {
        self.points.iter().find(|p| p.is(id))
    }

    pub(super) fn point_mut(&mut self, id: &str) -> Option<&mut TaskPoint> {
        self.points.iter_mut().find(|p| p.item.is(id))
    }

    /// `ids` with the first id of each point, once each, in order.
    pub fn point_ids(&self, ids: &[u64]) -> Vec<u64> {
        let mut out = Vec::new();
        for &id in ids {
            let id = self.point(id).map_or(id, |p| p.id);
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    }

    /// Adds a point, or gives a new text to the one `replaces` names.
    pub(super) fn write_point(
        &mut self,
        seq: u64,
        at: Timestamp,
        text: &str,
        review: bool,
        replaces: Option<u64>,
        place: Option<&PointPlace>,
    ) -> &mut TaskPoint {
        let next = 1 + self.numbers().max().unwrap_or_default();
        let known = replaces.and_then(|id| self.points.iter().position(|p| p.is(id)));
        let index = known.unwrap_or(self.points.len());
        if known.is_none() {
            let point = TaskPoint::new(seq, at, text, review);
            self.points.push(TaskPoint {
                number: next,
                ..point
            });
        }
        let point = &mut self.points[index];
        if known.is_some() {
            point.edit(seq, at, text, review);
        }
        if let Some(place) = place {
            point.place = Some(place.clone());
        }
        point
    }

    fn numbers(&self) -> impl Iterator<Item = u32> {
        let withdrawn = self.withdrawn.iter().map(|w| w.point.number);
        self.points.iter().map(|p| p.number).chain(withdrawn)
    }

    /// The points left out keep their order, after `ids`.
    pub(super) fn order_points(&mut self, ids: &[u64]) {
        let ids = self.point_ids(ids);
        let rank = |p: &TaskPoint| ids.iter().position(|id| *id == p.id);
        self.points.sort_by_key(|p| rank(p).unwrap_or(ids.len()));
    }

    pub(super) fn promise_points(&mut self, promised: &PointsPromised) {
        for id in &promised.ids {
            if let Some(point) = self.point_mut(&id.to_string()) {
                point.promised = promised.to;
            }
        }
    }

    /// `points` as a document, with its text. `None` without any point.
    pub fn points_document<'a>(
        points: impl IntoIterator<Item = &'a TaskPoint>,
    ) -> Option<(DocumentRecord, String)> {
        let points: Vec<&TaskPoint> = points.into_iter().collect();
        let first = points.first()?;
        let mut record = DocumentRecord::new(first.created_at, &Actor::Human);
        record.title = "Points added by the human".to_owned();
        record.version = 1;
        let mut text = String::new();
        for point in points {
            text.push_str(&format!("# {}\n\n{}\n\n", point.id, point.for_agent()));
            record.updated_at = record.updated_at.max(point.item.updated_at);
            record.items.push(point.item.clone());
        }
        Some((record, text))
    }
}

impl TaskState {
    pub(super) fn change_point(&mut self, at: Timestamp, changed: &PointChanged) {
        let Some(record) = self.record.as_mut() else {
            return;
        };
        let Some(index) = record.points.iter().position(|p| p.is(changed.id)) else {
            if changed.change == PointChange::Restored {
                record.give_back(changed.id);
            }
            return;
        };
        let point = &mut record.points[index];
        match &changed.change {
            PointChange::Judged { good, note, seen } => {
                return point.judge(at, *good, note.clone(), seen.clone());
            }
            PointChange::Restored => return point.restore(at),
            PointChange::TakenBack => return point.take_back(),
            PointChange::Withdrawn => {
                if point.was_received() {
                    return;
                }
                point.take_back();
                point.promised = None;
                let point = record.points.remove(index);
                record.withdrawn.push(WithdrawnPoint { point, index });
            }
            PointChange::Dropped { reason } => point.drop_it(at, reason.clone()),
            PointChange::MovedTo { task } => {
                point.drop_it(at, None);
                point.moved_to = Some(task.clone());
            }
        }
        // It does not leave with the planned launch any more.
        if let Some(launch) = self.scheduled.as_mut() {
            launch.points.retain(|p| *p != changed.id);
        }
    }

    /// Takes back a point nobody took. The last one leaves; another one is dropped, so that those
    /// after it keep their number.
    pub(super) fn remove_point(&mut self, at: Timestamp, id: u64) {
        let Some(record) = self.record.as_mut() else {
            return;
        };
        let Some(place) = record.points.iter().position(|p| p.is(id)) else {
            return;
        };
        if !record.points[place].is_waiting() {
            return;
        }
        let id = record.points[place].id;
        if place + 1 == record.points.len() {
            record.points.pop();
        } else {
            let item = &mut record.points[place].item;
            item.update(at, &Actor::Human, ItemStatus::Dropped, None, None);
        }
        if let Some(launch) = self.scheduled.as_mut() {
            launch.points.retain(|p| *p != id);
        }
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
            place: None,
            came_from: None,
            remark: None,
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
        let (document, text) = TaskRecord::points_document(&record.points).unwrap();
        assert_eq!((document.counts().done, document.counts().total), (1, 2));
        assert!(text.contains(&format!("# {}\n\nThe menu is slow", first.id)));
    }

    fn created() -> TaskEvent {
        TaskEvent::TaskCreated {
            task: "t".into(),
            title: "Task".into(),
            projects: vec![],
            groups: vec![],
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
        }
    }

    fn edited(id: u64, text: &str) -> TaskEvent {
        TaskEvent::PointAdded {
            text: text.into(),
            review: true,
            replaces: Some(id),
            place: None,
            came_from: None,
            remark: None,
        }
    }

    fn planned(points: Vec<u64>) -> TaskEvent {
        TaskEvent::LaunchScheduled {
            at: "2030-01-01T08:00:00Z".parse().unwrap(),
            orchestration: "default".into(),
            mode: crate::WorkMode::Worktree,
            repos: None,
            end: None,
            points,
            agent_review: false,
            code: vec![],
        }
    }

    fn commented(item: u64, text: &str) -> TaskEvent {
        TaskEvent::ItemCommented {
            document: TASK_POINTS.into(),
            item: item.to_string(),
            text: text.into(),
            by: Actor::Human,
        }
    }

    #[test]
    fn a_point_taken_back_never_renumbers_the_others() {
        let mut events = vec![created(), added("One"), added("Two"), added("Three")];
        events.push(planned(vec![3, 4]));
        events.push(TaskEvent::PointRemoved { id: 3 });
        let state = TaskState::replay(&envelopes(events.clone()));
        assert_eq!(state.scheduled.unwrap().points, [4]);
        let points = state.record.unwrap().points;
        let left: Vec<_> = points.iter().map(|p| (p.id, p.is_waiting())).collect();
        assert_eq!(left, [(2, true), (3, false), (4, true)]);
        assert_eq!(points[1].item.status, ItemStatus::Dropped);

        events.push(TaskEvent::PointRemoved { id: 4 });
        // A point an agent took stays.
        events.push(TaskEvent::PointsSubmitted {
            ids: vec![2],
            execution: "run".into(),
            sending: None,
            settles: None,
        });
        events.push(TaskEvent::PointRemoved { id: 2 });
        let points = TaskState::replay(&envelopes(events)).record.unwrap().points;
        assert_eq!(points.iter().map(|p| p.id).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(points[0].item.status, ItemStatus::Todo);
    }

    #[test]
    fn a_point_leaves_with_the_review_as_its_mark_says_after_an_edit() {
        let written = |replaces, review| TaskEvent::PointAdded {
            text: "The menu".into(),
            review,
            replaces,
            place: None,
            came_from: None,
            remark: None,
        };
        let promise = |to| {
            TaskEvent::PointsPromised(PointsPromised {
                ids: vec![2],
                to: Some(to),
            })
        };
        let after = |events: Vec<TaskEvent>| {
            let all: Vec<_> = std::iter::once(created()).chain(events).collect();
            let record = TaskState::replay(&envelopes(all)).record.unwrap();
            record.points[0].promised
        };
        let edit = |review| written(Some(2), review);
        let (next, look) = (PointPromise::NextBatch, PointPromise::Review);
        assert_eq!(after(vec![written(None, true), edit(false)]), None);
        assert_eq!(after(vec![written(None, false), edit(true)]), Some(look));
        // What was promised by hand stays when only the text changes, or for another moment.
        let by_hand = vec![written(None, false), promise(look), edit(false)];
        assert_eq!(after(by_hand), Some(look));
        let other = vec![written(None, true), promise(next), edit(false)];
        assert_eq!(after(other), Some(next));
    }

    /// The journal as every version of the app wrote it: an edit names the id it replaces.
    #[test]
    fn a_point_keeps_its_first_id_however_often_it_is_edited() {
        // Lines 1 to 9 of the journal.
        let mut events = vec![
            created(),
            added("Blue button"),
            added("Another one"),
            commented(2, "before the edits"),
            planned(vec![2]),
            edited(2, "Green button"),
            edited(6, "Red button"),
            commented(6, "with the second id"),
            commented(7, "with the last id"),
        ];
        let state = TaskState::replay(&envelopes(events.clone()));
        assert_eq!(state.scheduled.unwrap().points, [2]);
        let record = state.record.unwrap();
        let ids: Vec<u64> = record.points.iter().map(|p| p.id).collect();
        assert_eq!(ids, [2, 3], "it keeps its id and its place");
        let point = &record.points[0];
        assert_eq!((point.text.as_str(), point.review), ("Red button", true));
        assert_eq!(
            (point.item.id.as_str(), point.item.title.as_str()),
            ("2", "Red button")
        );
        assert_eq!(point.item.log.len(), 3, "what was said stays");
        assert!(point.is_waiting());

        // A plan, a status and a launch may name any of its ids.
        events.push(planned(vec![7, 3]));
        events.push(TaskEvent::ItemUpdated {
            document: TASK_POINTS.into(),
            item: "7".into(),
            status: ItemStatus::Doing,
            by: Actor::Human,
            note: None,
            agent: None,
        });
        events.push(TaskEvent::PointsSubmitted {
            ids: vec![6],
            execution: "run".into(),
            sending: None,
            settles: None,
        });
        let state = TaskState::replay(&envelopes(events));
        assert_eq!(state.scheduled.unwrap().points, [2, 3]);
        let record = state.record.unwrap();
        assert_eq!(record.points[0].item.status, ItemStatus::Doing);
        assert_eq!(record.points[0].submitted, Some("run".into()));
        assert_eq!(record.points[1].submitted, None);
    }
}
