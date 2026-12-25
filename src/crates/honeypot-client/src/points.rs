//! The points of a task: what the human wants done, one by one. Adding one is
//! [`BoardClient::add_point`](super::BoardClient) or [`PointsClient::new_point`]; the points
//! themselves come with the task ([`BoardTask::points`](super::board::BoardTask)), each with the
//! word that says where it is.
//!
//! [`PointsClient`] is a supertrait of [`super::ServiceClient`]; its HTTP and cached
//! implementations live in `points/`, the demo one in `mock/board/points/`. The defaults answer
//! "not found" (test clients). Routes: `honeypot-service/API.md`, "Points of a task".

use honeypot_core::projection::PointView;
use honeypot_core::{AgentRef, PointPlace, PointPromise, PrivatePoint, ReviewDraft, TaskId};
use serde::{Deserialize, Serialize};

use super::{ClientError, ClientResult};

mod cached;
mod http;

pub(super) use cached::{PointsKey, PointsValue, fetch};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct NewPoint {
    pub text: String,
    /// It leaves with the next review rather than with a launch.
    pub review: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<PointPlace>,
}

/// A new text for a point no agent has read. `None` leaves a field as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PointEdit {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<PointPlace>,
}

/// What the human thinks of an answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Judgement {
    /// `false`: to do again. No agent starts.
    pub good: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The version of the work they had before them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
}

/// Who gets the points, and when.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PointsRoute {
    pub to: Recipient,
    pub when: When,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Recipient {
    #[serde(flatten)]
    pub agent: AgentRef,
    /// What the human calls it.
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// In the middle of its turn, or at once when it waits for a message.
    Now,
    EndOfTurn,
}

/// What became of a draft of a review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftSaved {
    /// Kept, with its new revision.
    Saved(ReviewDraft),
    /// Another device wrote since: nothing was kept, here is what is there.
    Changed(ReviewDraft),
}

fn unknown<T>() -> ClientResult<T> {
    Err(ClientError::NotFound("points".into()))
}

/// `id` is any id of a point ([`TaskPoint::is`](honeypot_core::projection::TaskPoint::is)).
pub trait PointsClient {
    fn new_point(&self, task: &TaskId, point: &NewPoint) -> ClientResult<PointView> {
        let _ = (task, point);
        unknown()
    }
    /// Refused (`point_received`) once an agent has read it.
    fn edit_point(&self, task: &TaskId, id: u64, edit: &PointEdit) -> ClientResult<PointView> {
        let _ = (task, id, edit);
        unknown()
    }
    /// As if it was never asked. Refused (`point_received`) once an agent has read it.
    fn delete_point(&self, task: &TaskId, id: u64) -> ClientResult<()> {
        let _ = (task, id);
        unknown()
    }
    /// A point that was sent and that nothing read waits for the human again.
    fn take_back_point(&self, task: &TaskId, id: u64) -> ClientResult<()> {
        let _ = (task, id);
        unknown()
    }
    /// Not to be done any more; what was said about it stays.
    fn drop_point(&self, task: &TaskId, id: u64, reason: Option<&str>) -> ClientResult<()> {
        let _ = (task, id, reason);
        unknown()
    }
    /// Undoes the last deletion, drop or opinion.
    fn restore_point(&self, task: &TaskId, id: u64) -> ClientResult<PointView> {
        let _ = (task, id);
        unknown()
    }
    fn judge_point(&self, task: &TaskId, id: u64, says: &Judgement) -> ClientResult<PointView> {
        let _ = (task, id, says);
        unknown()
    }
    /// The points left out keep their order, after `ids`.
    fn order_points(&self, task: &TaskId, ids: &[u64]) -> ClientResult<()> {
        let _ = (task, ids);
        unknown()
    }
    /// They leave by themselves later. `None` cancels.
    fn promise_points(
        &self,
        task: &TaskId,
        ids: &[u64],
        to: Option<PointPromise>,
    ) -> ClientResult<()> {
        let _ = (task, ids, to);
        unknown()
    }

    /// Who would get points sent now; `None` when nobody works.
    fn points_route(&self, task: &TaskId) -> ClientResult<Option<PointsRoute>> {
        let _ = task;
        unknown()
    }
    /// Gives them to an agent at work. `to`: `None` for the one [`Self::points_route`] names.
    fn send_points(
        &self,
        task: &TaskId,
        ids: &[u64],
        to: Option<&AgentRef>,
    ) -> ClientResult<PointsRoute> {
        let _ = (task, ids, to);
        unknown()
    }
    /// A new task takes them; nothing starts. Without a title it gets the words of the first one.
    fn points_to_task(
        &self,
        task: &TaskId,
        ids: &[u64],
        title: Option<&str>,
    ) -> ClientResult<TaskId> {
        let _ = (task, ids, title);
        unknown()
    }

    /// The points the human keeps for themselves, oldest first. No agent ever gets them.
    fn private_points(&self, task: &TaskId) -> ClientResult<Vec<PrivatePoint>> {
        let _ = task;
        unknown()
    }
    fn add_private_point(
        &self,
        task: &TaskId,
        text: &str,
        place: Option<&PointPlace>,
    ) -> ClientResult<PrivatePoint> {
        let _ = (task, text, place);
        unknown()
    }
    /// Without a place, it keeps the one it has.
    fn edit_private_point(
        &self,
        task: &TaskId,
        id: &str,
        text: &str,
        place: Option<&PointPlace>,
    ) -> ClientResult<PrivatePoint> {
        let _ = (task, id, text, place);
        unknown()
    }
    fn delete_private_point(&self, task: &TaskId, id: &str) -> ClientResult<()> {
        let _ = (task, id);
        unknown()
    }
    /// It becomes a point of the task, with a number. No agent starts.
    fn share_private_point(
        &self,
        task: &TaskId,
        id: &str,
        review: bool,
    ) -> ClientResult<PointView> {
        let _ = (task, id, review);
        unknown()
    }

    /// The review being written, the same on every device. Empty when nothing is written.
    fn review_draft(&self, task: &TaskId) -> ClientResult<ReviewDraft> {
        let _ = task;
        unknown()
    }
    /// `draft.revision` is the one it was read at.
    fn save_review_draft(&self, task: &TaskId, draft: &ReviewDraft) -> ClientResult<DraftSaved> {
        let _ = (task, draft);
        unknown()
    }
    /// The review was sent, or given up.
    fn empty_review_draft(&self, task: &TaskId, revision: u64) -> ClientResult<DraftSaved> {
        let _ = (task, revision);
        unknown()
    }
}
