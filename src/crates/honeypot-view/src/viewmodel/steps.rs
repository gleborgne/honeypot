//! Steps of an execution: how they look, what they say and who works on them.

use honeypot_client::*;
use honeypot_core::StepState;
use honeypot_core::accounts::AccountsView;
use honeypot_i18n::{tr, trf};

use super::{format_age_seconds, format_span, seconds_since};
use crate::accounts::quota_name;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepVisual {
    Done,
    Running,
    Human,
    Todo,
    Failed,
}

pub fn step_visual(step: &StepView) -> StepVisual {
    match (step.state, step.kind) {
        (StepState::Succeeded | StepState::Skipped, _) => StepVisual::Done,
        (StepState::Running, _) => StepVisual::Running,
        (StepState::Failed, _) => StepVisual::Failed,
        (StepState::WaitingHuman, _) | (StepState::Queued, StepKind::HumanGate) => {
            StepVisual::Human
        }
        (StepState::Queued, _) => StepVisual::Todo,
    }
}

pub fn step_kind_key(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Agent => "ui.step.kind.agent",
        StepKind::Supervised => "ui.step.kind.supervised",
        StepKind::HumanGate => "ui.step.kind.human_gate",
        StepKind::Action => "ui.step.kind.action",
        StepKind::Loop => "ui.step.kind.loop",
    }
}

/// "supervised · 3 agents": the kind, then the technical detail. For a human gate the detail
/// starts with the raw YAML gate kind ("review", "question"): known kinds go through the catalog.
pub fn step_meta(step: &StepView) -> String {
    let kind = tr(step_kind_key(step.kind));
    if step.detail.is_empty() {
        return kind.to_string();
    }
    let detail = if step.kind == StepKind::HumanGate {
        let (gate, rest) = match step.detail.split_once(" · ") {
            Some((gate, rest)) => (gate, Some(rest)),
            None => (step.detail.as_str(), None),
        };
        let gate = match gate {
            "review" => tr("ui.step.gate.review"),
            "question" => tr("ui.step.gate.question"),
            other => other.to_owned(),
        };
        match rest {
            Some(rest) => format!("{gate} · {rest}"),
            None => gate,
        }
    } else {
        step.detail.clone()
    };
    format!("{kind} · {detail}")
}

/// "started 5 min ago" for the step that runs or waits for the human, when its start is known.
pub fn step_started_text(step: &StepView, now: jiff::Timestamp) -> Option<String> {
    if !matches!(step.state, StepState::Running | StepState::WaitingHuman) {
        return None;
    }
    let started = step.started_at?;
    Some(
        trf(
            "ui.cockpit.step_started",
            &[("age", format_age_seconds(seconds_since(started, now)))],
        )
        .to_string(),
    )
}

/// How long an ended step ran ("4 min"), when both ends are known.
pub fn step_duration(step: &StepView) -> Option<String> {
    let (started, ended) = (step.started_at?, step.ended_at?);
    Some(format_span(seconds_since(started, ended)))
}

/// Why an agent of a step waits for a slot.
pub fn queue_text(queued: &QueuedStep, accounts: &AccountsView) -> String {
    let quota = || ("quota", quota_name(accounts, &queued.quota));
    match queued.reason {
        QueueReason::QuotaPaused => trf("ui.lifecycle.queue.quota_paused", &[quota()]),
        QueueReason::HarnessLimit(limit) => trf(
            "ui.lifecycle.queue.harness_limit",
            &[quota(), ("limit", limit.to_string())],
        ),
        QueueReason::TaskLimit(limit) => trf(
            "ui.lifecycle.queue.task_limit",
            &[("limit", limit.to_string())],
        ),
        QueueReason::ProjectLimit(limit) => trf(
            "ui.lifecycle.queue.project_limit",
            &[("limit", limit.to_string())],
        ),
        QueueReason::TotalLimit(limit) => trf(
            "ui.lifecycle.queue.total_limit",
            &[("limit", limit.to_string())],
        ),
        QueueReason::Ready => tr("ui.lifecycle.queue.ready"),
    }
    .to_string()
}

/// "who works on this step, with what": `analyst · codex · gpt-5`, then the agents a
/// supervisor may call (`can call dev, dev-codex`).
pub fn step_agents_text(agents: &[StepAgent]) -> (Option<String>, Option<String>) {
    let line = |a: &StepAgent| match &a.model {
        Some(model) => format!("{} · {} · {}", a.name, a.harness, model),
        None => format!("{} · {}", a.name, a.harness),
    };
    let main = agents
        .iter()
        .filter(|a| a.role != AgentRole::SubAgent)
        .map(line)
        .collect::<Vec<_>>();
    let calls = agents
        .iter()
        .filter(|a| a.role == AgentRole::SubAgent)
        .map(|a| a.name.clone())
        .collect::<Vec<_>>();
    (
        (!main.is_empty()).then(|| main.join(", ")),
        (!calls.is_empty())
            .then(|| trf("ui.lifecycle.step.calls", &[("names", calls.join(", "))]).to_string()),
    )
}

#[cfg(test)]
mod tests;
