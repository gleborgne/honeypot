use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::RequestPlan;
use crate::projection::{ExecutionState, ThreadEntry, ThreadItem};
use crate::{AgentRef, AgentRunStatus, ExecutionId, PlanStatus};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRequest {
    pub agent: AgentRef,
    pub label: Option<String>,
    pub plan: RequestPlan,
    pub running: bool,
    pub quiet_since: Option<Timestamp>,
    pub quiet_actions: u32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRequests {
    pub text: String,
    pub at: Timestamp,
    pub main: Option<AgentRequest>,
    pub team: Vec<AgentRequest>,
    pub earlier: Vec<PastRequest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastRequest {
    pub text: String,
    pub ended: Option<Timestamp>,
    pub steps: usize,
    pub results: Vec<String>,
}

pub struct RunRequests {
    pub main: Option<AgentRef>,
    pub agents: Vec<AgentRequest>,
}

impl RunRequests {
    pub fn of(execution: &ExecutionId, state: &ExecutionState) -> Self {
        let main = state
            .agents
            .iter()
            .filter(|(_, track)| track.parent.is_none())
            .max_by_key(|(id, track)| {
                (
                    track.status.is_live(),
                    state
                        .requests
                        .get(*id)
                        .and_then(|history| history.plans.last())
                        .map(|plan| plan.start.seq),
                )
            })
            .map(|(id, _)| AgentRef {
                execution: execution.clone(),
                agent: id.clone(),
            });
        let mut agents = Vec::new();
        for (id, history) in &state.requests {
            let Some(track) = state.agents.get(id) else {
                continue;
            };
            let wait = state.agent_wait(id);
            let running = track.status == AgentRunStatus::Running && wait.is_none();
            for (index, plan) in history.plans.iter().enumerate() {
                let latest = index + 1 == history.plans.len();
                let mut plan = plan.clone();
                if latest
                    && let Some(open) = track.pulse.actions.iter().rev().find(|action| {
                        action.seq >= plan.start.seq && !super::tells_progress(&action.tool)
                    })
                {
                    plan.action = Some(open.clone());
                }
                let working = latest && running && plan.end.is_none();
                agents.push(AgentRequest {
                    agent: AgentRef {
                        execution: execution.clone(),
                        agent: id.clone(),
                    },
                    label: track.label.clone(),
                    plan,
                    running: working,
                    quiet_since: latest.then_some(track.pulse.tracking.quiet_since).flatten(),
                    quiet_actions: if latest {
                        track.pulse.tracking.quiet_actions
                    } else {
                        0
                    },
                });
            }
        }
        Self { main, agents }
    }
}

pub fn completed_results(plan: &RequestPlan) -> Vec<String> {
    plan.steps
        .iter()
        .filter(|step| step.status == PlanStatus::Completed)
        .map(|step| {
            step.result
                .as_deref()
                .filter(|result| !result.trim().is_empty())
                .unwrap_or(&step.title)
                .to_owned()
        })
        .filter(|text| !text.trim().is_empty())
        .collect()
}

pub fn task_requests(
    description: &str,
    created: Timestamp,
    thread: &[ThreadEntry],
    runs: &[RunRequests],
    recipient: Option<&AgentRef>,
) -> Option<TaskRequests> {
    let latest = thread.iter().rev().find_map(|entry| match &entry.item {
        ThreadItem::Message {
            from,
            to,
            text,
            message,
            ..
        } if from.is_human() => Some((entry.ts, to.as_ref(), text.as_str(), message.as_deref())),
        _ => None,
    });
    let origin = runs.iter().rev().find_map(|run| run.main.as_ref());
    let lead = latest.and_then(|(_, to, _, _)| to).or(recipient).or(origin);
    let agents: Vec<_> = runs.iter().flat_map(|run| &run.agents).collect();
    let main = if let Some((at, to, text, message)) = latest {
        agents
            .iter()
            .rev()
            .find(|work| match message {
                Some(message) => to == Some(&work.agent) && takes(&work.plan, message),
                None => takes_words(&work.plan, at, text),
            })
            .map(|work| (*work).clone())
    } else {
        agents
            .iter()
            .rev()
            .find(|work| Some(&work.agent) == lead && work.plan.message.is_none())
            .map(|work| (*work).clone())
    };
    if latest.is_none() && main.is_none() {
        return None;
    }
    // The last message still waits for the end of the turn: the agent works on what it was
    // asked before.
    let before = agents
        .iter()
        .rev()
        .find(|work| main.is_none() && work.running && Some(&work.agent) == lead)
        .map(|work| (*work).clone());
    let (at, text) = match (&before, latest) {
        (Some(work), _) => asked(&work.plan).map_or((created, description.to_owned()), |text| {
            (work.plan.start.at, without_heading(text).to_owned())
        }),
        (None, Some((at, _, text, _))) => (at, text.to_owned()),
        (None, None) => (created, description.to_owned()),
    };
    let main = main.or(before);
    // Those who still work do, whatever was written since they started.
    let mut team: Vec<_> = agents
        .iter()
        .filter(|work| work.running)
        .map(|work| (*work).clone())
        .collect();
    if let Some(work) = &main {
        team.retain(|other| other.agent != work.agent);
    }
    let mut earlier = Vec::new();
    if latest.is_some() {
        let shown = |work: &AgentRequest| {
            main.as_ref().is_some_and(|current| {
                current.agent == work.agent && current.plan.start.seq == work.plan.start.seq
            })
        };
        if let Some(initial) = agents.iter().rev().find(|work| {
            work.plan.message.is_none()
                && Some(&work.agent) == lead
                && !work.plan.steps.is_empty()
                && !shown(work)
        }) {
            earlier.push((created, past(initial, description.to_owned())));
        }
        earlier.extend(agents.iter().filter_map(|work| {
            let plan = &work.plan;
            let text = plan.text.as_ref()?;
            (plan.start.at < at && !shown(work))
                .then(|| (plan.start.at, past(work, without_heading(text).to_owned())))
        }));
        earlier.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    }
    Some(TaskRequests {
        text,
        at,
        main,
        team,
        earlier: earlier.into_iter().map(|(_, request)| request).collect(),
    })
}

/// What the engine writes above a message to the task, for the agent that gets it.
const TO_TASK: &str = "The user wrote to the task:\n\n";

fn without_heading(text: &str) -> &str {
    text.strip_prefix(TO_TASK).unwrap_or(text)
}

/// The message opened this request, or was added to it.
fn takes(plan: &RequestPlan, message: &str) -> bool {
    plan.message.as_deref() == Some(message) || plan.added.iter().any(|added| added.id == message)
}

/// The same for a message to the task, which only its words link to its agent.
fn takes_words(plan: &RequestPlan, at: Timestamp, text: &str) -> bool {
    let same = |sent: &str| sent.strip_prefix(TO_TASK) == Some(text);
    plan.start.at >= at && plan.text.as_deref().is_some_and(same)
        || plan.added.iter().any(|added| same(&added.text))
}

/// The last words of the human the agent works on.
fn asked(plan: &RequestPlan) -> Option<&str> {
    let added = plan.added.last().map(|added| added.text.as_str());
    added.or(plan.text.as_deref())
}

fn past(work: &AgentRequest, text: String) -> PastRequest {
    PastRequest {
        text,
        ended: work.plan.end.map(|mark| mark.at),
        steps: work.plan.steps.len(),
        results: completed_results(&work.plan),
    }
}
