//! Which agents have a say on a point: those of the run that has it now. What the human decided
//! stands, whatever an agent that comes late says.

use super::{TASK_POINTS, TaskPoint, TaskRecord};
use crate::{Actor, AgentRef, ExecutionId, ItemStatus};

impl TaskPoint {
    /// The human judged its last answer, dropped it or gave it to another task: no agent has it
    /// until they send it again. A note "to do again" is theirs until then.
    fn is_settled(&self) -> bool {
        let dropped = || {
            let mut said = self.item.log.iter().rev().filter(|e| e.status.is_some());
            self.item.status == ItemStatus::Dropped && said.next().is_some_and(|e| e.by.is_human())
        };
        self.moved_to.is_some() || self.opinion().is_some() || dropped()
    }

    /// Its last round, or the agent it was given to since, is one of `family`.
    fn is_held_by(&self, family: &[ExecutionId]) -> bool {
        let given = self.item.agent.as_ref().map(|a| &a.execution);
        let round = self.rounds.last();
        let worker = round.and_then(|r| Some(&r.worker.as_ref()?.execution));
        let sent = round.and_then(|r| r.execution.as_ref());
        let mut holders = given.into_iter().chain(worker).chain(sent);
        holders.any(|run| family.contains(run))
    }
}

impl TaskRecord {
    /// `execution`, the run that started it, and so on.
    fn family(&self, execution: &ExecutionId) -> Vec<ExecutionId> {
        let mut family = vec![execution.clone()];
        while let Some(origin) = family
            .last()
            .and_then(|run| self.execution(run)?.origin.as_ref())
            .filter(|origin| !family.contains(&origin.execution))
        {
            family.push(origin.execution.clone());
        }
        family
    }

    /// The points `execution` has now: sent to it, or to a run above it, and read, or taken by
    /// one of its agents. The others are not its business, nor those the human judged or closed.
    pub fn entrusted_to(&self, execution: &ExecutionId) -> Vec<&TaskPoint> {
        let family = self.family(execution);
        self.points
            .iter()
            .filter(|p| !p.is_settled() && p.carried_by().is_none() && p.is_held_by(&family))
            .collect()
    }

    /// Whether the journal holds what `by` says of a point against what came before: a journal
    /// may hold the words of an agent the point was taken from.
    pub(super) fn may_speak(&self, point: &TaskPoint, by: &AgentRef) -> bool {
        if point.is_settled() {
            return false;
        }
        // Its agent may answer before the journal says that it read the message.
        if let Some((execution, agent, _)) = point.carried_by() {
            return *execution == by.execution && agent == by.agent;
        }
        let family = self.family(&by.execution);
        let had_it = point.rounds.iter().rev().skip(1).any(|round| {
            let worker = round.worker.as_ref().map(|w| &w.execution);
            let mut runs = round.execution.iter().chain(worker);
            runs.any(|run| family.contains(run))
        });
        // An agent may handle a point nobody sent.
        !had_it || point.is_held_by(&family)
    }

    /// What `by` says of the item `id` of `document` comes too late.
    pub(super) fn is_too_late(&self, document: &str, id: &str, by: &Actor) -> bool {
        let point = || self.points.iter().find(|p| p.item.is(id));
        document == TASK_POINTS
            && by
                .agent()
                .zip(point())
                .is_some_and(|(by, point)| !self.may_speak(point, by))
    }
}
