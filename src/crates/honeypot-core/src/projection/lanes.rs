//! Agent lanes of an execution (the cockpit), folded from its journal.
//!
//! A pure function over the events, like [`super::transcript`]: it works for running,
//! ended and restarted executions alike. Executions journaled before the lane events
//! existed give no lanes.

use std::collections::BTreeMap;

use jiff::Timestamp;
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
            _ => {}
        }
    }
    out
}

/// When each agent (running id) last did something: a message, a tool call or its result,
/// the end of a turn, an error, a session or status change. What a human sent does not count.
pub fn last_activity(events: &[EventEnvelope<ExecutionEvent>]) -> BTreeMap<String, Timestamp> {
    let mut out = BTreeMap::new();
    for env in events {
        let agent = match &env.event {
            ExecutionEvent::AgentMessage { agent, .. }
            | ExecutionEvent::AgentImages { agent, .. }
            | ExecutionEvent::ToolCall { agent, .. }
            | ExecutionEvent::ToolResult { agent, .. }
            | ExecutionEvent::AgentTurnCompleted { agent, .. }
            | ExecutionEvent::AgentTurnStopped { agent, .. }
            | ExecutionEvent::ConversationCompacted { agent, .. }
            | ExecutionEvent::AgentError { agent, .. }
            | ExecutionEvent::AgentSessionStarted { agent, .. }
            | ExecutionEvent::AgentRegistered { agent, .. }
            | ExecutionEvent::AgentStatusChanged { agent, .. }
            | ExecutionEvent::AgentProgress { agent, .. } => agent,
            _ => continue,
        };
        out.insert(agent.clone(), env.ts);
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

    #[test]
    fn last_activity_is_the_agents_latest_event() {
        let events = envelopes(vec![
            registered("dev-1", AgentRole::StepAgent, None),
            ExecutionEvent::ToolCall {
                step: StepId::from("build"),
                agent: "dev-1".into(),
                tool: "Read".into(),
                input: serde_json::Value::Null,
                call_id: None,
            },
            registered("dev-2", AgentRole::StepAgent, None),
            ExecutionEvent::HumanMessage {
                step: StepId::from("build"),
                agent: "dev-1".into(),
                id: "m1".into(),
                text: "hi".into(),
                attachments: Vec::new(),
                delivery: crate::event::MessageDelivery::Immediate,
                by: crate::Actor::Human,
            },
        ]);
        let last = last_activity(&events);
        assert_eq!(last["dev-1"], events[1].ts);
        assert_eq!(last["dev-2"], events[2].ts);
    }
}
