use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::pulse::{Activity, OpenAction, target_of};
use super::said::plain;
use super::tells_progress;
use crate::{Actor, AgentRunStatus, EventEnvelope, ExecutionEvent, PlanStatus};

mod details;
mod task;
pub use details::{Evidence, EvidenceKind, step_evidence};
pub use task::{
    AgentRequest, PastRequest, RunRequests, TaskRequests, completed_results, task_requests,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub seq: u64,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestStep {
    pub number: u32,
    pub title: String,
    pub result: Option<String>,
    pub status: PlanStatus,
    pub start: Option<Mark>,
    pub end: Option<Mark>,
}

/// Characters kept of the last words of an agent.
const MOST_SAID: usize = 240;

/// A message read within a turn: its id and its words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddedMessage {
    pub id: String,
    pub text: String,
}

/// A plan and its boundaries, without any step evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestPlan {
    pub message: Option<String>,
    pub text: Option<String>,
    /// What the human added while the agent worked: it goes on with the same plan.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<AddedMessage>,
    pub start: Mark,
    pub end: Option<Mark>,
    pub finished: bool,
    pub steps: Vec<RequestStep>,
    pub current: Option<u32>,
    pub total: Option<u32>,
    pub action: Option<OpenAction>,
    /// The last words of the agent for this request, without their Markdown marks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

impl RequestPlan {
    fn new(start: Mark) -> Self {
        Self {
            message: None,
            text: None,
            added: Vec::new(),
            start,
            end: None,
            finished: false,
            steps: Vec::new(),
            current: None,
            total: None,
            action: None,
            said: None,
        }
    }

    fn close_step(&mut self, mark: Mark) {
        for step in &mut self.steps {
            if step.start.is_some() && step.end.is_none() {
                step.end = Some(mark);
            }
        }
    }

    fn end(&mut self, mark: Mark, finished: bool) {
        self.close_step(mark);
        self.end.get_or_insert(mark);
        self.finished = finished;
        if finished {
            self.current = None;
            for step in &mut self.steps {
                step.status = PlanStatus::Completed;
            }
        }
    }

    fn report(&mut self, progress: &crate::Progress, mark: Mark) {
        if self.finished {
            return;
        }
        let current = (progress.current > 0).then_some(progress.current);
        if self.current != current {
            self.close_step(mark);
        }
        self.current = current;
        self.total = progress.total;
        if progress.steps.is_empty() {
            if let (Some(number), Some(title)) = (current, &progress.step) {
                for step in &mut self.steps {
                    if step.number < number {
                        step.status = PlanStatus::Completed;
                    }
                }
                let candidate = crate::PlanStep {
                    title: title.clone(),
                    status: PlanStatus::InProgress,
                    result: None,
                };
                let step = self.make_step(number, &candidate, mark);
                self.steps.retain(|step| step.number != number);
                self.steps.push(step);
                self.steps.sort_by_key(|step| step.number);
            }
        } else {
            self.steps = progress
                .steps
                .iter()
                .enumerate()
                .map(|(index, step)| self.make_step(index as u32 + 1, step, mark))
                .collect();
        }
        if progress.finished {
            self.end(mark, true);
        }
    }

    fn make_step(&self, number: u32, step: &crate::PlanStep, mark: Mark) -> RequestStep {
        let before = self
            .steps
            .iter()
            .find(|before| before.number == number && before.title == step.title)
            .or_else(|| {
                self.steps
                    .iter()
                    .find(|before| before.title == step.title && before.number != number)
            });
        let start = before.and_then(|step| step.start);
        let end = before.and_then(|step| step.end);
        let active = step.status == PlanStatus::InProgress;
        RequestStep {
            number,
            title: step.title.clone(),
            result: step.result.clone(),
            status: step.status,
            start: start.or(active.then_some(mark)),
            end: end.or_else(|| (start.is_some() && !active).then_some(mark)),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestHistory {
    pub plans: Vec<RequestPlan>,
    /// Messages that may open a turn later. A message within a turn does not replace its plan.
    pending: BTreeMap<String, (u64, String)>,
}

impl RequestHistory {
    fn rotate(&mut self, mark: Mark, message: &str) {
        if self.plans.last().and_then(|plan| plan.message.as_deref()) == Some(message) {
            return;
        }
        if let Some(plan) = self.plans.last_mut() {
            plan.end.get_or_insert(mark);
            plan.close_step(mark);
        }
        let mut plan = RequestPlan::new(mark);
        plan.message = Some(message.to_owned());
        if let Some((sent, text)) = self.pending.remove(message) {
            plan.text = Some(text);
            self.pending.retain(|_, (seq, _)| *seq > sent);
        }
        self.plans.push(plan);
    }

    /// The agent reads `message` in the turn that runs.
    fn add(&mut self, message: &str) {
        let Some(plan) = self.plans.last_mut().filter(|plan| plan.end.is_none()) else {
            return;
        };
        let known = plan.message.as_deref() == Some(message)
            || plan.added.iter().any(|added| added.id == message);
        if let Some((_, text)) = self.pending.get(message).filter(|_| !known) {
            plan.added.push(AddedMessage {
                id: message.to_owned(),
                text: text.clone(),
            });
        }
    }
}

pub(super) fn fold(
    histories: &mut BTreeMap<String, RequestHistory>,
    envelope: &EventEnvelope<ExecutionEvent>,
) {
    use ExecutionEvent as E;
    let mark = Mark {
        seq: envelope.seq,
        at: envelope.ts,
    };
    let event = &envelope.event;
    match event {
        E::HumanMessage {
            agent,
            id,
            text,
            by,
            delivery,
            ..
        } => {
            if by.is_human() || matches!(by, Actor::Concierge) {
                let history = histories.entry(agent.clone()).or_default();
                history.pending.insert(id.clone(), (mark.seq, text.clone()));
                if *delivery == crate::MessageDelivery::Immediate {
                    match envelope.v < 4 {
                        true => history.rotate(mark, id),
                        false => history.add(id),
                    }
                }
            }
        }
        // Since version 4, a message that opens a request resets the plan before it is delivered.
        E::HumanMessageDelivered { agent, message, .. } => {
            if let Some(history) = histories.get_mut(agent) {
                match envelope.v < 4 {
                    true => history.rotate(mark, message),
                    false => history.add(message),
                }
            }
        }
        E::AgentPlanReset { agent, message, .. } => {
            histories
                .entry(agent.clone())
                .or_default()
                .rotate(mark, message);
        }
        E::AgentProgress {
            agent, progress, ..
        } => {
            let history = histories.entry(agent.clone()).or_default();
            if history.plans.is_empty() {
                history.plans.push(RequestPlan::new(mark));
            }
            if let Some(plan) = history.plans.last_mut() {
                plan.report(progress, mark);
            }
        }
        E::AgentRegistered { agent, .. } => {
            let history = histories.entry(agent.clone()).or_default();
            if history.plans.is_empty() {
                history.plans.push(RequestPlan::new(mark));
            }
        }
        E::AgentTurnCompleted { agent, .. } if envelope.v < 4 => {
            if let Some(plan) = current(histories, agent)
                && plan.end.is_none()
                && !plan.steps.is_empty()
                && plan
                    .steps
                    .iter()
                    .all(|step| step.status == PlanStatus::Completed)
            {
                plan.end(mark, true);
            }
        }
        E::AgentMessage { agent, text, .. } if !text.trim().is_empty() => {
            if let Some(plan) = current(histories, agent) {
                plan.said = Some(plain(text).chars().take(MOST_SAID).collect());
            }
        }
        E::AgentPlanFinished { agent, .. } => {
            finish(histories, agent, mark, true);
        }
        E::AgentStatusChanged { agent, status, .. } if !status.is_live() => {
            finish(histories, agent, mark, *status == AgentRunStatus::Succeeded);
        }
        E::ToolCall {
            agent,
            tool,
            input,
            call_id,
            ..
        } if !tells_progress(tool) => {
            if let Some(plan) = current(histories, agent) {
                plan.action = Some(OpenAction {
                    call: call_id.clone().unwrap_or_default(),
                    tool: tool.clone(),
                    activity: Activity::of_tool(tool),
                    target: target_of(input).map(|text| text.chars().take(200).collect()),
                    agents: Vec::new(),
                    purpose: None,
                    started_at: mark.at,
                    seq: mark.seq,
                });
            }
        }
        _ => {}
    }
}

fn current<'a>(
    histories: &'a mut BTreeMap<String, RequestHistory>,
    agent: &str,
) -> Option<&'a mut RequestPlan> {
    histories.get_mut(agent)?.plans.last_mut()
}

fn finish(
    histories: &mut BTreeMap<String, RequestHistory>,
    agent: &str,
    mark: Mark,
    success: bool,
) {
    if let Some(plan) = current(histories, agent)
        && plan.end.is_none()
    {
        plan.end(mark, success);
    }
}

#[cfg(test)]
mod tests;
