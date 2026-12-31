//! Agent lanes of an execution (the cockpit), folded from its journal.
//!
//! A pure function over the events, like [`super::transcript`]: it works for running,
//! ended and restarted executions alike. Executions journaled before the lane events
//! existed give no lanes.

use serde::{Deserialize, Serialize};

use crate::event::{EventEnvelope, ExecutionEvent};
use crate::{AgentRole, AgentRunStatus, Progress, StepId};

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
    /// Running id of the agent that created it.
    pub parent: Option<String>,
    /// Short name its parent gave it, else the one it took.
    pub label: Option<String>,
    /// Named worktree it works in (`None`: the workspace of the run).
    #[serde(default)]
    pub worktree: Option<String>,
    /// Its last report.
    #[serde(default)]
    pub progress: Option<Progress>,
}

/// The agents of an execution, in registration order. When an id is registered again
/// (an execution resumed after a restart numbers its agents from 1 again), the latest
/// registration replaces the earlier one.
pub fn lanes(events: &[EventEnvelope<ExecutionEvent>]) -> Vec<AgentLane> {
    let mut out: Vec<AgentLane> = Vec::new();
    let mut earlier = std::collections::BTreeMap::new();
    for env in events {
        match &env.event {
            ExecutionEvent::AgentRegistered {
                step,
                agent,
                name,
                role,
                repo,
                parent,
                label,
                worktree,
                ..
            } => {
                let lane = AgentLane {
                    id: agent.clone(),
                    name: name.clone(),
                    step: step.clone(),
                    role: *role,
                    status: AgentRunStatus::Queued,
                    repo: repo.clone(),
                    parent: parent.clone(),
                    label: label.clone(),
                    worktree: worktree.clone(),
                    progress: None,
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
            ExecutionEvent::AgentProgress {
                agent,
                progress,
                label,
                ..
            } => {
                if let Some(lane) = out.iter_mut().find(|l| l.id == *agent) {
                    lane.progress = Some(progress.clone());
                    if label.is_some() {
                        lane.label.clone_from(label);
                    }
                }
            }
            ExecutionEvent::AgentRenamed { agent, label, .. } => {
                if let Some(lane) = out.iter_mut().find(|l| l.id == *agent) {
                    lane.label = Some(label.clone());
                }
            }
            ExecutionEvent::AgentPlanReset { agent, .. } => {
                if let Some(lane) = out.iter_mut().find(|l| l.id == *agent) {
                    earlier.extend(lane.progress.take().map(|plan| (agent.clone(), plan)));
                }
            }
            // Answered without a plan: the one of before still tells how far it went.
            ExecutionEvent::AgentTurnCompleted { agent, .. } => {
                if let Some(plan) = earlier.remove(agent)
                    && let Some(lane) = out.iter_mut().find(|l| l.id == *agent)
                {
                    lane.progress.get_or_insert(plan);
                }
            }
            ExecutionEvent::AgentPlanFinished { agent, .. } => {
                if let Some(progress) = out
                    .iter_mut()
                    .find(|l| l.id == *agent)
                    .and_then(|lane| lane.progress.as_mut())
                {
                    progress.finish();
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
            label: None,
            worktree: None,
            key: None,
            prompt: None,
            optional: false,
            early_result: false,
            worker: false,
            runs_on: Default::default(),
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
    fn the_name_the_human_gives_replaces_the_one_of_the_agent() {
        let named = |label: &str| ExecutionEvent::AgentRenamed {
            step: StepId::from("build"),
            agent: "dev-1".into(),
            label: label.into(),
        };
        let events = envelopes(vec![
            registered("dev-1", AgentRole::StepAgent, None),
            named("Front door"),
            named("Unique addresses"),
        ]);
        assert_eq!(lanes(&events)[0].label.as_deref(), Some("Unique addresses"));
        let state: crate::projection::ExecutionState = crate::Projection::replay(&events);
        let label = state.agents["dev-1"].label.as_deref();
        assert_eq!(label, Some("Unique addresses"));
    }

    #[test]
    fn journals_without_lane_events_give_none() {
        assert!(lanes(&[]).is_empty());
    }
}
