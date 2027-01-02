//! [`PointsClient`](super::PointsClient) of the cached client: reads from the snapshot.

use super::*;
use crate::ServiceClient;
use crate::cache::{CachedClient, Key, Value};
use honeypot_api::changes::Topic;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum PointsKey {
    Route(TaskId),
    Private(TaskId),
    Draft(TaskId),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PointsValue {
    Route(Option<PointsRoute>),
    Private(Vec<PrivatePoint>),
    Draft(Box<ReviewDraft>),
}

pub(crate) fn fetch(client: &dyn ServiceClient, key: &PointsKey) -> ClientResult<PointsValue> {
    Ok(match key {
        PointsKey::Route(task) => PointsValue::Route(client.points_route(task)?),
        PointsKey::Private(task) => PointsValue::Private(client.private_points(task)?),
        PointsKey::Draft(task) => PointsValue::Draft(Box::new(client.review_draft(task)?)),
    })
}

/// Reads a value of the cache; the last argument is a variant of both enums.
macro_rules! cached {
    ($client:expr, $variant:ident($task:expr)) => {
        $client.read(
            Key::Points(PointsKey::$variant($task.clone())),
            |v| match v {
                Value::Points(PointsValue::$variant(x)) => Some(x.clone()),
                _ => None,
            },
        )
    };
}

impl CachedClient {
    /// The draft is written while the human types: nothing else is read again.
    fn wrote_draft(
        &self,
        task: &TaskId,
        saved: ClientResult<DraftSaved>,
    ) -> ClientResult<DraftSaved> {
        self.wrote_only(Key::Points(PointsKey::Draft(task.clone())), saved)
    }
}

impl PointsClient for CachedClient {
    fn new_point(&self, task: &TaskId, point: &NewPoint) -> ClientResult<PointView> {
        self.wrote_task(task, &[Topic::Work], self.inner().new_point(task, point))
    }

    fn edit_point(&self, task: &TaskId, id: u64, edit: &PointEdit) -> ClientResult<PointView> {
        self.wrote_task(
            task,
            &[Topic::Work],
            self.inner().edit_point(task, id, edit),
        )
    }

    fn delete_point(&self, task: &TaskId, id: u64) -> ClientResult<()> {
        self.wrote_task(task, &[Topic::Work], self.inner().delete_point(task, id))
    }

    fn take_back_point(&self, task: &TaskId, id: u64) -> ClientResult<()> {
        self.wrote_task(task, &[Topic::Work], self.inner().take_back_point(task, id))
    }

    fn drop_point(&self, task: &TaskId, id: u64, reason: Option<&str>) -> ClientResult<()> {
        self.wrote_task(
            task,
            &[Topic::Work],
            self.inner().drop_point(task, id, reason),
        )
    }

    fn restore_point(&self, task: &TaskId, id: u64) -> ClientResult<PointView> {
        self.wrote_task(task, &[Topic::Work], self.inner().restore_point(task, id))
    }

    fn judge_point(&self, task: &TaskId, id: u64, says: &Judgement) -> ClientResult<PointView> {
        self.wrote_task(
            task,
            &[Topic::Work],
            self.inner().judge_point(task, id, says),
        )
    }

    fn order_points(&self, task: &TaskId, ids: &[u64]) -> ClientResult<()> {
        self.wrote_task(task, &[Topic::Work], self.inner().order_points(task, ids))
    }

    fn promise_points(
        &self,
        task: &TaskId,
        ids: &[u64],
        to: Option<PointPromise>,
    ) -> ClientResult<()> {
        self.wrote_task(
            task,
            &[Topic::Work],
            self.inner().promise_points(task, ids, to),
        )
    }

    fn points_route(&self, task: &TaskId) -> ClientResult<Option<PointsRoute>> {
        cached!(self, Route(task))
    }

    fn send_points(
        &self,
        task: &TaskId,
        ids: &[u64],
        to: Option<&AgentRef>,
    ) -> ClientResult<PointsRoute> {
        self.wrote(self.inner().send_points(task, ids, to))
    }

    fn points_to_task(
        &self,
        task: &TaskId,
        ids: &[u64],
        title: Option<&str>,
    ) -> ClientResult<TaskId> {
        self.wrote(self.inner().points_to_task(task, ids, title))
    }

    fn private_points(&self, task: &TaskId) -> ClientResult<Vec<PrivatePoint>> {
        cached!(self, Private(task))
    }

    fn add_private_point(
        &self,
        task: &TaskId,
        text: &str,
        place: Option<&PointPlace>,
    ) -> ClientResult<PrivatePoint> {
        self.wrote_task(
            task,
            &[Topic::Private],
            self.inner().add_private_point(task, text, place),
        )
    }

    fn edit_private_point(
        &self,
        task: &TaskId,
        id: &str,
        text: &str,
        place: Option<&PointPlace>,
    ) -> ClientResult<PrivatePoint> {
        self.wrote_task(
            task,
            &[Topic::Private],
            self.inner().edit_private_point(task, id, text, place),
        )
    }

    fn delete_private_point(&self, task: &TaskId, id: &str) -> ClientResult<()> {
        self.wrote_task(
            task,
            &[Topic::Private],
            self.inner().delete_private_point(task, id),
        )
    }

    fn share_private_point(
        &self,
        task: &TaskId,
        id: &str,
        review: bool,
    ) -> ClientResult<PointView> {
        self.wrote_task(
            task,
            &[Topic::Work, Topic::Private],
            self.inner().share_private_point(task, id, review),
        )
    }

    fn review_draft(&self, task: &TaskId) -> ClientResult<ReviewDraft> {
        cached!(self, Draft(task)).map(|d| *d)
    }

    fn save_review_draft(&self, task: &TaskId, draft: &ReviewDraft) -> ClientResult<DraftSaved> {
        self.wrote_draft(task, self.inner().save_review_draft(task, draft))
    }

    fn empty_review_draft(&self, task: &TaskId, revision: u64) -> ClientResult<DraftSaved> {
        self.wrote_draft(task, self.inner().empty_review_draft(task, revision))
    }
}
