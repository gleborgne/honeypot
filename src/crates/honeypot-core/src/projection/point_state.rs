//! The one word that says where a point is. Every screen, every count and every command of the
//! human takes it from here.

use std::ops::Deref;

use serde::{Deserialize, Serialize};

use super::{ExecutionState, TaskPoint, TaskRecord};
use crate::{ExecutionId, ExecutionStatus, ItemStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointState {
    /// An agent handled it: the human says if it is good.
    ToCheck,
    /// The human wants it done again, or the agent that had it stopped before its answer.
    ToResume,
    /// HoneyPot has it, nothing read it yet.
    Sent,
    Doing,
    Available,
    /// The human found it good.
    Good,
    Dropped,
}

impl PointState {
    /// The human may give it to an agent.
    pub fn can_leave(self) -> bool {
        matches!(self, Self::Available | Self::ToResume)
    }

    /// Nothing is left to do.
    pub fn is_closed(self) -> bool {
        matches!(self, Self::Good | Self::Dropped)
    }
}

/// `run_is_live`: whether an agent of that run may still answer, see
/// [`ExecutionState::may_answer`].
pub fn point_state(point: &TaskPoint, run_is_live: impl Fn(&ExecutionId) -> bool) -> PointState {
    if point.item.status == ItemStatus::Dropped {
        return PointState::Dropped;
    }
    match point.opinion() {
        Some(opinion) if opinion.good => return PointState::Good,
        Some(_) => return PointState::ToResume,
        None => {}
    }
    if point.item.status.is_handled() {
        return PointState::ToCheck;
    }
    let Some(round) = point.open_round() else {
        return PointState::Available;
    };
    if round.received_at.is_none() {
        return PointState::Sent;
    }
    let worker = round.worker.as_ref().map(|w| &w.execution);
    let mut runs = round.execution.iter().chain(worker);
    match runs.any(run_is_live) {
        true => PointState::Doing,
        false => PointState::ToResume,
    }
}

/// A point with the word that says where it is, as the service sends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "SentPoint")]
pub struct PointView {
    #[serde(flatten)]
    pub point: TaskPoint,
    pub state: PointState,
}

impl PointView {
    pub fn new(point: &TaskPoint, run_is_live: impl Fn(&ExecutionId) -> bool) -> Self {
        Self {
            state: point_state(point, run_is_live),
            point: point.clone(),
        }
    }
}

impl Deref for PointView {
    type Target = TaskPoint;

    fn deref(&self) -> &TaskPoint {
        &self.point
    }
}

/// An older service, on another machine, sends no word: its points are read as if every run
/// went on.
#[derive(Deserialize)]
struct SentPoint {
    #[serde(flatten)]
    point: TaskPoint,
    state: Option<PointState>,
}

impl From<SentPoint> for PointView {
    fn from(sent: SentPoint) -> Self {
        Self {
            state: sent
                .state
                .unwrap_or_else(|| point_state(&sent.point, |_| true)),
            point: sent.point,
        }
    }
}

impl TaskRecord {
    /// The points `execution` was given: sent to it, or to a run above it, or taken by one of its
    /// agents. The others are not its business.
    pub fn entrusted_to(&self, execution: &ExecutionId) -> Vec<&TaskPoint> {
        let mut family = vec![execution.clone()];
        while let Some(origin) = family
            .last()
            .and_then(|run| self.execution(run)?.origin.as_ref())
            .filter(|origin| !family.contains(&origin.execution))
        {
            family.push(origin.execution.clone());
        }
        let ours = |run: &ExecutionId| family.contains(run);
        self.points
            .iter()
            .filter(|point| {
                point
                    .item
                    .agent
                    .as_ref()
                    .is_some_and(|a| ours(&a.execution))
                    || point.rounds.iter().any(|round| {
                        let worker = round.worker.as_ref().map(|w| &w.execution);
                        round.received_at.is_some()
                            && round.execution.iter().chain(worker).any(ours)
                    })
            })
            .collect()
    }
}

impl ExecutionState {
    /// Whether one of its agents may still answer without the human doing anything more than
    /// they were asked. A review where every agent is done is not: what they left goes back to
    /// the human, who sends it with their corrections.
    pub fn may_answer(&self) -> bool {
        use ExecutionStatus as S;
        let agent = || self.agents.values().any(|a| a.status.is_live());
        match self.status() {
            S::Queued | S::Running | S::WaitingAnswer | S::Paused | S::PausedQuota => true,
            // An agent may go on talking after the end of its run.
            S::WaitingReview | S::Succeeded | S::Failed | S::Cancelled => agent(),
            S::Interrupted => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_travels_with_its_state_and_an_older_service_may_leave_it_out() {
        let at = "2026-12-01T08:00:00Z".parse().unwrap();
        let point = TaskPoint::new(3, at, "Logo", false);
        let view = PointView {
            state: PointState::Sent,
            point,
        };
        let mut json = serde_json::to_value(&view).unwrap();
        assert_eq!(json["state"], "sent");
        assert_eq!(json["id"], 3);
        assert_eq!(
            serde_json::from_value::<PointView>(json.clone()).unwrap(),
            view
        );
        json.as_object_mut().unwrap().remove("state");
        let old: PointView = serde_json::from_value(json).unwrap();
        assert_eq!((old.state, old.id), (PointState::Available, 3));
    }
}
