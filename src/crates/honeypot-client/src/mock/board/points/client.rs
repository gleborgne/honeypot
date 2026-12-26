//! [`PointsClient`] of the mock: it refuses what the service refuses.

use honeypot_core::projection::PointState;
use honeypot_core::{PointsOrdered, PointsReceived};

use super::*;
use crate::mock::MockClient;
use crate::points::{
    DraftSaved, Judgement, NewPoint, PointEdit, PointsClient, PointsRoute, Recipient, When,
};

pub(super) fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: "demo".into(),
    }
}

fn no_point() -> ClientError {
    ClientError::NotFound("point".into())
}

/// One task of the demo while a call changes its points.
struct Task<'a> {
    card: TaskCard,
    closed: bool,
    points: &'a mut Points,
}

impl Task<'_> {
    fn open(&self) -> ClientResult<()> {
        match self.closed {
            true => Err(refused("task_closed")),
            false => Ok(()),
        }
    }

    fn view(&self, id: u64) -> ClientResult<PointView> {
        let point = self.points.record().point(id).ok_or_else(no_point)?;
        Ok(PointView::new(point, |run| live(&self.card, run)))
    }

    fn can_leave(&self, id: u64) -> bool {
        self.view(id).is_ok_and(|p| p.state.can_leave())
    }

    /// A point no agent has read, that may change or go.
    fn unread(&self, id: u64) -> ClientResult<PointView> {
        let point = self.view(id)?;
        match point.state {
            _ if point.was_received() => Err(refused("point_received")),
            PointState::Available | PointState::Sent => Ok(point),
            _ => Err(refused("stale_points")),
        }
    }

    /// The first id of each point: known, and once each.
    fn known(&self, ids: &[u64]) -> ClientResult<Vec<u64>> {
        for id in ids {
            self.view(*id)?;
        }
        let first = self.points.record().point_ids(ids);
        match !ids.is_empty() && first.len() == ids.len() {
            true => Ok(first),
            false => Err(refused("invalid_points")),
        }
    }
}

fn worded(text: &str) -> ClientResult<()> {
    match text.trim().is_empty() {
        true => Err(refused("empty_point")),
        false => Ok(()),
    }
}

fn placed(place: Option<PointPlace>) -> ClientResult<Option<PointPlace>> {
    match place {
        None => Ok(None),
        Some(place) => match place.bounded() {
            Some(place) => Ok(Some(place)),
            None => Err(refused("invalid_place")),
        },
    }
}

/// Who gets points now: the agent in charge. The one of `t-mails` reads its messages at the end
/// of its turn.
fn route(state: &State, card: &TaskCard) -> Option<PointsRoute> {
    let lead = glance::glance(state, card).lead?;
    Some(PointsRoute {
        when: match card.id.as_str() {
            "t-mails" => When::EndOfTurn,
            _ => When::Now,
        },
        to: Recipient {
            label: lead.label.clone().unwrap_or_else(|| lead.id.clone()),
            agent: AgentRef {
                execution: lead.execution,
                agent: lead.id,
            },
        },
    })
}

impl MockClient {
    fn on_points<T>(
        &self,
        task: &TaskId,
        f: impl FnOnce(Task<'_>) -> ClientResult<T>,
    ) -> ClientResult<T> {
        let mut s = self.lock();
        let (card, closed) = s.card(task)?;
        let (card, closed) = (card.clone(), closed.is_some());
        let points = s.points.entry(task.clone()).or_default();
        let done = f(Task {
            card,
            closed,
            points,
        })?;
        s.changed();
        Ok(done)
    }

    fn read_points<T>(&self, task: &TaskId, f: impl FnOnce(&Points) -> T) -> ClientResult<T> {
        let s = self.lock();
        s.card(task)?;
        Ok(match s.points.get(task) {
            Some(points) => f(points),
            None => f(&Points::default()),
        })
    }

    fn write_draft(&self, task: &TaskId, draft: ReviewDraft) -> ClientResult<DraftSaved> {
        let kept = self.read_points(task, |points| points.draft.clone())?;
        if kept.revision != draft.revision {
            return Ok(DraftSaved::Changed(kept));
        }
        self.on_points(task, |t| {
            t.open()?;
            t.points.draft = ReviewDraft {
                revision: draft.revision + 1,
                at: Some(Timestamp::now()),
                ..draft
            };
            Ok(DraftSaved::Saved(t.points.draft.clone()))
        })
    }
}

impl PointsClient for MockClient {
    fn new_point(&self, task: &TaskId, point: &NewPoint) -> ClientResult<PointView> {
        self.on_points(task, |t| {
            t.open()?;
            worded(&point.text)?;
            let place = placed(point.place.clone())?;
            let id = (t.points).add(Timestamp::now(), &point.text, point.review, place);
            t.view(id)
        })
    }

    fn edit_point(&self, task: &TaskId, id: u64, edit: &PointEdit) -> ClientResult<PointView> {
        self.on_points(task, |t| {
            t.open()?;
            worded(&edit.text)?;
            let point = t.unread(id)?;
            let edited = TaskEvent::PointAdded {
                text: edit.text.clone(),
                review: edit.review.unwrap_or(point.review),
                replaces: Some(point.id),
                place: placed(edit.place.clone())?.map(Box::new),
                came_from: None,
                remark: None,
            };
            t.points.write(Timestamp::now(), edited);
            t.view(id)
        })
    }

    fn delete_point(&self, task: &TaskId, id: u64) -> ClientResult<()> {
        self.on_points(task, |t| {
            let id = t.unread(id)?.id;
            t.points
                .change(Timestamp::now(), id, PointChange::Withdrawn);
            Ok(())
        })
    }

    fn take_back_point(&self, task: &TaskId, id: u64) -> ClientResult<()> {
        self.on_points(task, |t| {
            let point = t.view(id)?;
            match point.state {
                PointState::Available => {}
                PointState::Sent => {
                    let back = PointChange::TakenBack;
                    t.points.change(Timestamp::now(), point.id, back);
                }
                _ => return Err(refused("point_received")),
            }
            Ok(())
        })
    }

    fn drop_point(&self, task: &TaskId, id: u64, reason: Option<&str>) -> ClientResult<()> {
        self.on_points(task, |t| {
            let point = t.view(id)?;
            match point.state {
                PointState::Dropped => return Ok(()),
                PointState::Good => return Err(refused("stale_points")),
                _ => {}
            }
            let now = Timestamp::now();
            t.points.change(now, point.id, PointChange::TakenBack);
            let reason = reason.map(str::trim).filter(|r| !r.is_empty());
            let reason = reason.map(str::to_owned);
            t.points
                .change(now, point.id, PointChange::Dropped { reason });
            Ok(())
        })
    }

    fn restore_point(&self, task: &TaskId, id: u64) -> ClientResult<PointView> {
        self.on_points(task, |t| {
            let record = t.points.record();
            let withdrawn = record.withdrawn.iter().any(|w| w.point.is(id));
            let restores = match t.view(id) {
                Err(e) if !withdrawn => return Err(e),
                Err(_) => true,
                Ok(point) => {
                    point.moved_to.is_none()
                        && (point.state == PointState::Dropped || point.opinion().is_some())
                }
            };
            if !restores {
                return Err(refused("nothing_to_restore"));
            }
            t.points.change(Timestamp::now(), id, PointChange::Restored);
            t.view(id)
        })
    }

    fn judge_point(&self, task: &TaskId, id: u64, says: &Judgement) -> ClientResult<PointView> {
        self.on_points(task, |t| {
            let point = t.view(id)?;
            let judged = point.opinion().is_some() && point.state != PointState::Dropped;
            if point.state != PointState::ToCheck && !judged {
                return Err(refused("nothing_to_judge"));
            }
            let judged = PointChange::Judged {
                good: says.good,
                note: says.note.clone().filter(|n| !n.trim().is_empty()),
                seen: says.seen.clone(),
            };
            t.points.change(Timestamp::now(), point.id, judged);
            t.view(id)
        })
    }

    fn order_points(&self, task: &TaskId, ids: &[u64]) -> ClientResult<()> {
        self.on_points(task, |t| {
            let ids = t.known(ids)?;
            let ordered = TaskEvent::PointsOrdered(PointsOrdered { ids });
            t.points.write(Timestamp::now(), ordered);
            Ok(())
        })
    }

    fn promise_points(
        &self,
        task: &TaskId,
        ids: &[u64],
        to: Option<PointPromise>,
    ) -> ClientResult<()> {
        self.on_points(task, |t| {
            let ids = t.known(ids)?;
            if to.is_some() {
                t.open()?;
                if !ids.iter().all(|id| t.can_leave(*id)) {
                    return Err(refused("stale_points"));
                }
            }
            t.points.promise(Timestamp::now(), ids, to);
            Ok(())
        })
    }

    fn points_route(&self, task: &TaskId) -> ClientResult<Option<PointsRoute>> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        Ok(route(&s, card))
    }

    fn send_points(
        &self,
        task: &TaskId,
        ids: &[u64],
        to: Option<&AgentRef>,
    ) -> ClientResult<PointsRoute> {
        let route = self.points_route(task)?;
        self.on_points(task, |t| {
            t.open()?;
            let ids = t.known(ids)?;
            if !ids.iter().all(|id| t.can_leave(*id)) {
                return Err(refused("stale_points"));
            }
            let mut route = route.ok_or_else(|| refused("nobody_at_work"))?;
            if let Some(to) = to.filter(|to| **to != route.to.agent) {
                route.to = Recipient {
                    agent: to.clone(),
                    label: to.agent.clone(),
                };
            }
            let AgentRef { execution, agent } = route.to.agent.clone();
            let now = Timestamp::now();
            t.points.message(now, ids.clone(), &route.to.agent);
            if route.when == When::Now {
                let received = PointsReceived {
                    ids,
                    execution,
                    agent,
                };
                t.points.write(now, TaskEvent::PointsReceived(received));
            }
            Ok(route)
        })
    }

    fn points_to_task(
        &self,
        task: &TaskId,
        ids: &[u64],
        title: Option<&str>,
    ) -> ClientResult<TaskId> {
        let (ids, points) = self.on_points(task, |t| {
            let ids = t.known(ids)?;
            let points = ids.iter().map(|id| t.view(*id));
            let points = points.collect::<ClientResult<Vec<_>>>()?;
            match points.iter().any(|p| p.state.is_closed()) {
                true => Err(refused("stale_points")),
                false => Ok((ids, points)),
            }
        })?;
        let old = self.board_task(task)?;
        let title = title.map(str::trim).filter(|t| !t.is_empty());
        let new = self.add_task(NewTask {
            title: title.unwrap_or(&points[0].item.title).to_owned(),
            description: String::new(),
            links: Links {
                projects: old.own_projects,
                groups: old.groups,
            },
        })?;
        let now = Timestamp::now();
        self.on_points(&new, |t| {
            for point in &points {
                let note = point.opinion().and_then(|o| o.note.as_deref());
                let text = match note {
                    Some(note) => format!("{}\n\n{note}", point.text),
                    None => point.text.clone(),
                };
                let id = (t.points).add(now, &text, point.review, point.place.clone());
                t.points
                    .promise(now, vec![id], Some(PointPromise::NextBatch));
            }
            Ok(())
        })?;
        self.on_points(task, |t| {
            for id in ids {
                t.points.change(now, id, PointChange::TakenBack);
                let moved = PointChange::MovedTo { task: new.clone() };
                t.points.change(now, id, moved);
            }
            Ok(())
        })?;
        Ok(new)
    }

    fn private_points(&self, task: &TaskId) -> ClientResult<Vec<PrivatePoint>> {
        self.read_points(task, |points| points.private.clone())
    }

    fn add_private_point(
        &self,
        task: &TaskId,
        text: &str,
        place: Option<&PointPlace>,
    ) -> ClientResult<PrivatePoint> {
        self.on_points(task, |t| {
            t.open()?;
            worded(text)?;
            // The journal counts for the ids: it never goes back.
            t.points.seq += 1;
            let point = PrivatePoint {
                id: format!("private-{}", t.points.seq),
                at: Timestamp::now(),
                text: text.into(),
                place: placed(place.cloned())?.map(Box::new),
            };
            t.points.private.push(point.clone());
            Ok(point)
        })
    }

    fn edit_private_point(
        &self,
        task: &TaskId,
        id: &str,
        text: &str,
        place: Option<&PointPlace>,
    ) -> ClientResult<PrivatePoint> {
        self.on_points(task, |t| {
            t.open()?;
            worded(text)?;
            let place = placed(place.cloned())?;
            let point = t.points.private.iter_mut().find(|p| p.id == id);
            let point = point.ok_or_else(no_point)?;
            point.text = text.into();
            if let Some(place) = place {
                point.place = Some(Box::new(place));
            }
            Ok(point.clone())
        })
    }

    fn delete_private_point(&self, task: &TaskId, id: &str) -> ClientResult<()> {
        self.on_points(task, |t| {
            t.open()?;
            let at = t.points.private.iter().position(|p| p.id == id);
            t.points.private.remove(at.ok_or_else(no_point)?);
            Ok(())
        })
    }

    fn share_private_point(
        &self,
        task: &TaskId,
        id: &str,
        review: bool,
    ) -> ClientResult<PointView> {
        self.on_points(task, |t| {
            t.open()?;
            let at = t.points.private.iter().position(|p| p.id == id);
            let point = t.points.private.remove(at.ok_or_else(no_point)?);
            let place = point.place.map(|place| *place);
            let id = (t.points).add(Timestamp::now(), &point.text, review, place);
            t.view(id)
        })
    }

    fn review_draft(&self, task: &TaskId) -> ClientResult<ReviewDraft> {
        self.read_points(task, |points| points.draft.clone())
    }

    fn save_review_draft(&self, task: &TaskId, draft: &ReviewDraft) -> ClientResult<DraftSaved> {
        if !draft.fits() {
            return Err(refused("draft_too_long"));
        }
        self.keeps_draft()?;
        self.write_draft(task, draft.clone())
    }

    fn empty_review_draft(&self, task: &TaskId, revision: u64) -> ClientResult<DraftSaved> {
        let empty = ReviewDraft {
            revision,
            ..ReviewDraft::default()
        };
        self.write_draft(task, empty)
    }
}

#[cfg(test)]
mod tests;
