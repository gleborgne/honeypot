//! Agent lanes of an execution (the cockpit), folded from its journal.
//!
//! A pure function over the events, like [`super::transcript`]: it works for running,
//! ended and restarted executions alike. Executions journaled before the lane events
//! existed give no lanes.

use serde::{Deserialize, Serialize};

use crate::event::{EventEnvelope, ExecutionEvent};
use crate::{AgentRole, AgentRunStatus, StepId};

/// One agent of an execution, as last journaled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentLane {
    /// Running id (`dev-1`).
    pub id: String,
    /// Agent definition name (`dev`).
    pub name: String,
    pub step: StepId,
    pub role: AgentRole,
    pub status: AgentRunStatus,
    pub repo: Option<String>,
    /// Running id of the supervisor of a sub-agent.
    pub parent: Option<String>,
}

/// The agents of an execution, in registration order. When an id is registered again
/// (an execution resumed after a restart numbers its agents from 1 again), the latest
/// registration replaces the earlier one.
pub fn lanes(events: &[EventEnvelope<ExecutionEvent>]) -> Vec<AgentLane> {
    let mut out: Vec<AgentLane> = Vec::new();
    for env in events {
        match &env.event {
            ExecutionEvent::AgentRegistered {
                step,
                agent,
                name,
                role,
                repo,
                parent,
            } => {
                let lane = AgentLane {
                    id: agent.clone(),
                    name: name.clone(),
                    step: step.clone(),
                    role: *role,
                    status: AgentRunStatus::Queued,
                    repo: repo.clone(),
                    parent: parent.clone(),
                };
                match out.iter_mut().find(|l| l.id == *agent) {
                    Some(existing) => *existing = lane,
                    None => out.push(lane),
                }
            }
            ExecutionEvent::AgentStatusChanged { agent, status, .. } => {
                if let Some(lane) = out.iter_mut().find(|l| l.id == *agent) {
                    lane.status = *status;
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::test_util::envelopes;

    fn registered(agent: &str, role: AgentRole, parent: Option<&str>) -> ExecutionEvent {
        ExecutionEvent::AgentRegistered {
            step: StepId::from("build"),
            agent: agent.to_owned(),
            name: agent.split('-').next().unwrap().to_owned(),
            role,
            repo: None,
            parent: parent.map(str::to_owned),
        }
    }

    fn status(agent: &str, status: AgentRunStatus) -> ExecutionEvent {
        ExecutionEvent::AgentStatusChanged {
            step: StepId::from("build"),
            agent: agent.to_owned(),
            status,
        }
    }

    #[test]
    fn folds_registration_and_status() {
        let events = envelopes(vec![
            registered("lead-1", AgentRole::Supervisor, None),
            status("lead-1", AgentRunStatus::Running),
            registered("dev-2", AgentRole::SubAgent, Some("lead-1")),
            status("dev-2", AgentRunStatus::Succeeded),
            status("lead-1", AgentRunStatus::Failed),
        ]);
        let lanes = lanes(&events);
        assert_eq!(lanes.len(), 2);
        assert_eq!(lanes[0].status, AgentRunStatus::Failed);
        assert_eq!(lanes[1].parent.as_deref(), Some("lead-1"));
        assert_eq!(lanes[1].status, AgentRunStatus::Succeeded);
    }

    #[test]
    fn a_new_registration_of_the_same_id_replaces_the_lane() {
        let events = envelopes(vec![
            registered("dev-1", AgentRole::StepAgent, None),
            status("dev-1", AgentRunStatus::Failed),
            registered("dev-1", AgentRole::StepAgent, None),
        ]);
        let lanes = lanes(&events);
        assert_eq!(lanes.len(), 1);
        assert_eq!(lanes[0].status, AgentRunStatus::Queued);
    }

    #[test]
    fn journals_without_lane_events_give_none() {
        assert!(lanes(&[]).is_empty());
    }
}
