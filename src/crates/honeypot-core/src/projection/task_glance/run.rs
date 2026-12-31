//! What the glance of a task takes from one of its runs. Small and owned: the state of a run is
//! only borrowed for the time of one reading.

use std::hash::{DefaultHasher, Hash, Hasher};

use jiff::Timestamp;

use super::*;
use crate::event::HumanRequestKind;
use crate::projection::execution::AgentTrack;
use crate::projection::{ExecutionState, OpenAction, PendingKind, PendingRequest};
use crate::{ExecutionStatus, PlanStatus, Progress, StepId, StepState};

/// An agent at work, as the glance shows it, and what its place in the list depends on.
#[derive(Debug, Clone)]
pub(super) struct SeenAgent {
    pub agent: GlanceAgent,
    /// Nobody created it.
    pub chief: bool,
}

impl SeenAgent {
    /// It does something, and waits for nothing.
    pub fn works(&self) -> bool {
        self.agent.status == AgentRunStatus::Running && self.agent.wait.is_none()
    }
}

/// One run of a task, read once.
#[derive(Debug, Clone)]
pub struct RunGlance {
    pub(super) execution: ExecutionId,
    /// None of its agents is at work.
    pub(super) over: bool,
    pub(super) last_agent_end: Option<Timestamp>,
    pub(super) resumed_at: Option<Timestamp>,
    /// One of its agents may still answer ([`ExecutionState::may_answer`]).
    pub(super) live: bool,
    /// Those that are not over.
    pub(super) agents: Vec<SeenAgent>,
    /// The lists of its agents: those in charge first.
    pub(super) lists: Vec<PlanCount>,
    pub(super) recipe: Option<PlanCount>,
    pub(super) said: Option<Said>,
    pub(super) tests: Vec<TestResult>,
    /// The files written: a mark of their place, and when.
    pub(super) written: Vec<(u64, Timestamp)>,
    pub(super) steps_done: Vec<GlanceFact>,
    /// What its agents ask in their conversation and wait for: the question alone.
    pub(super) asked: Vec<String>,
}

impl RunGlance {
    pub(in crate::projection) fn execution(&self) -> &ExecutionId {
        &self.execution
    }

    pub(in crate::projection) fn said(&self) -> Option<&Said> {
        self.said.as_ref()
    }

    pub fn of(execution: &ExecutionId, state: &ExecutionState) -> Self {
        let label = |id: &str| state.agents.get(id).and_then(|a| a.label.clone());
        // One may talk again after the end of its run.
        let over = state.agents.values().all(|a| !a.status.is_live());
        let agents = state
            .agents
            .iter()
            .filter(|(_, track)| track.status.is_live() && !over)
            .map(|(id, track)| SeenAgent {
                agent: agent(execution, id, track, state),
                chief: track.parent.is_none(),
            })
            .collect();
        let work = &state.work;
        Self {
            execution: execution.clone(),
            last_agent_end: state
                .agents
                .values()
                .filter(|a| !a.status.is_live())
                .filter_map(|a| a.pulse.status_since)
                .max(),
            resumed_at: state.resumed_at,
            over,
            live: state.may_answer(),
            agents,
            lists: lists(state, over),
            recipe: recipe(state),
            said: work.said.as_ref().map(|said| Said {
                text: said.text.clone(),
                execution: execution.clone(),
                agent: said.agent.clone(),
                label: label(&said.agent),
                at: said.at,
            }),
            tests: work.tests.clone(),
            written: work
                .written
                .iter()
                .map(|(key, written)| (mark(key), written.at))
                .collect(),
            steps_done: work
                .steps_done
                .iter()
                .map(|step| GlanceFact {
                    at: step.at,
                    kind: FactKind::StepDone {
                        text: step.text.clone(),
                    },
                })
                .collect(),
            asked: state.pending.values().filter_map(asked).collect(),
        }
    }
}

/// The first line is the question, the rest explains it. The question of a step of the recipe is
/// another one, even in the words of a document: the answer to one is not the answer to the other.
fn asked(request: &PendingRequest) -> Option<String> {
    use HumanRequestKind as K;
    match &request.kind {
        PendingKind::Human {
            kind: K::AskHuman | K::AskParent,
            prompt,
            ..
        } => prompt.trim().lines().next().map(str::to_owned),
        _ => None,
    }
}

fn mark(key: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

fn agent(
    execution: &ExecutionId,
    id: &str,
    track: &AgentTrack,
    state: &ExecutionState,
) -> GlanceAgent {
    let wait = state.agent_wait(id);
    let action = match wait {
        Some(_) => None,
        None => track.pulse.actions.last().map(action),
    };
    let since = match (&wait, &action) {
        (Some(wait), _) => wait.since,
        (None, Some(action)) => Some(action.started_at),
        (None, None) => None,
    };
    GlanceAgent {
        execution: execution.clone(),
        id: id.to_owned(),
        label: track.label.clone(),
        status: track.status,
        since: since.or(track.pulse.status_since),
        wait: wait.as_ref().map(|w| w.reason),
        wait_for: wait.map(|w| w.agents).unwrap_or_default(),
        action,
    }
}

fn action(open: &OpenAction) -> GlanceAction {
    GlanceAction {
        tool: open.tool.clone(),
        activity: open.activity,
        target: open.target.clone(),
        purpose: open.purpose.clone(),
        started_at: open.started_at,
    }
}

/// The lists of the agents at work, those in charge first. When nobody works any more, the ones
/// of the agents in charge stay: they tell how far it went.
fn lists(state: &ExecutionState, over: bool) -> Vec<PlanCount> {
    let mut found: Vec<(bool, PlanCount)> = state
        .agents
        .iter()
        .filter(|(_, a)| match over {
            true => a.parent.is_none(),
            false => a.status.is_live(),
        })
        .filter_map(|(id, track)| {
            let progress = track.progress.as_ref()?;
            let first = state.work.agents.get(id).map_or(0, |w| w.first_steps);
            let count = list(id, track, progress, first)?;
            Some((track.parent.is_some(), count))
        })
        .collect();
    found.sort_by_key(|(child, _)| *child);
    found.into_iter().map(|(_, count)| count).collect()
}

fn list(id: &str, track: &AgentTrack, progress: &Progress, first: u32) -> Option<PlanCount> {
    let total = progress.total.filter(|total| *total > 0)?;
    let is = |status: PlanStatus| progress.steps.iter().filter(move |s| s.status == status);
    let (mut done, mut doing) = match progress.steps.is_empty() {
        false => (
            is(PlanStatus::Completed).count() as u32,
            is(PlanStatus::InProgress).count() as u32,
        ),
        true => (progress.current.saturating_sub(1).min(total), 1),
    };
    // Its last report is often older than the end of its work. An older journal does not say that
    // the plan is finished: the success of the agent does.
    let older = !track.pulse.tracking.by_request && track.status == AgentRunStatus::Succeeded;
    if progress.finished || older {
        (done, doing) = (total, 0);
    }
    let current = match doing {
        0 => None,
        _ => is(PlanStatus::InProgress)
            .next()
            .map(|s| s.title.clone())
            .or_else(|| progress.step.clone()),
    };
    Some(PlanCount {
        kind: PlanKind::Agent,
        owner: Some(id.to_owned()),
        owner_label: track.label.clone(),
        done,
        doing: doing.min(total - done),
        total,
        added: total.saturating_sub(first),
        current: current.filter(|step| !step.trim().is_empty()),
    })
}

/// The steps of a recipe that runs. An agent alone, then the review of the human, is no recipe:
/// "step 1 of 2" would say nothing about its work.
fn recipe(state: &ExecutionState) -> Option<PlanCount> {
    let over = state.is_finished() || state.lifecycle == ExecutionStatus::Interrupted;
    let steps = state.resolved_config["root"]["steps"].as_array()?;
    let works = |kind: &serde_json::Value| {
        let kind = kind.as_str().unwrap_or_default();
        !matches!(kind, "human_gate" | "action")
    };
    if over || steps.iter().filter(|s| works(&s["type"])).count() < 2 {
        return None;
    }
    let mut count = PlanCount {
        kind: PlanKind::Recipe,
        owner: state.resolved_config["root"]["name"]
            .as_str()
            .map(str::to_owned),
        owner_label: None,
        done: 0,
        doing: 0,
        total: steps.len() as u32,
        added: 0,
        current: None,
    };
    for id in steps.iter().filter_map(|s| s["id"].as_str()) {
        match state.steps.get(&StepId::from(id)).map(|s| s.state) {
            Some(StepState::Succeeded | StepState::Skipped) => count.done += 1,
            Some(StepState::Running | StepState::WaitingHuman) => {
                count.doing += 1;
                count.current.get_or_insert_with(|| id.to_owned());
            }
            _ => {}
        }
    }
    Some(count)
}
