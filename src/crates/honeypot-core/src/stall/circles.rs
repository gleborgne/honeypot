//! An agent that works and gets nowhere: the same check fails again and again, the same file is
//! written between checks that fail, or its memory is shortened without a result in between.
//!
//! One alert per agent, the plainest cause first. A dismissed one comes back after
//! [`RETURNS_AFTER`] new failures: the journal of the task keeps how many there were
//! (`{alert}+{failures}`), and the alert that comes back has another id (`{alert}.2`).

use std::collections::BTreeSet;

use super::*;
use crate::projection::{AgentWork, ErrorGroup, FailingCheck, MAX_ATTEMPTS, RewrittenFile};

/// New failures that bring a dismissed alert back.
const RETURNS_AFTER: u32 = 3;

/// A situation that calls for an alert, dismissed or not.
struct Circle {
    alert: StallAlert,
    /// What the human has already seen of it, counted.
    failures: u32,
}

/// Whether the repeated error `group` needs no alert of its own: the agent goes in circles, or a
/// check passed since, and the errors before it are history.
pub(super) fn judges(
    state: &ExecutionState,
    thresholds: &StallThresholds,
    group: &ErrorGroup,
) -> bool {
    let mut at_work = at_work(state, thresholds).filter(|_| group.check);
    at_work
        .find(|(id, _)| **id == group.agent)
        .is_some_and(|(_, work)| {
            work.passed_at.is_some_and(|at| at > group.first_at)
                || work.failing.iter().any(|f| fails(f, thresholds))
                || work.rewritten.iter().any(|f| comes_back(f, thresholds))
        })
}

fn fails(check: &FailingCheck, thresholds: &StallThresholds) -> bool {
    check.count >= thresholds.same_check_failures
}

fn comes_back(file: &RewrittenFile, thresholds: &StallThresholds) -> bool {
    file.writes >= thresholds.same_file_writes && file.failures >= thresholds.same_file_failures
}

/// The alerts of the agents that go in circles, without those `dismissed` holds.
pub(super) fn circles(
    execution: &ExecutionId,
    state: &ExecutionState,
    thresholds: &StallThresholds,
    dismissed: &BTreeSet<String>,
) -> Vec<StallAlert> {
    at_work(state, thresholds)
        .filter_map(|(id, work)| {
            let found = of_agent(execution, state, thresholds, id, work);
            found
                .into_iter()
                .find_map(|circle| standing(circle, dismissed))
        })
        .collect()
}

/// What the journal keeps when the human dismisses the alert `id`; `None` when it is of another
/// rule, or over.
pub(super) fn dismissal(
    execution: &ExecutionId,
    state: &ExecutionState,
    thresholds: &StallThresholds,
    id: &str,
) -> Option<String> {
    let found = at_work(state, thresholds)
        .flat_map(|(agent, work)| of_agent(execution, state, thresholds, agent, work))
        .find(|circle| {
            let rest = id.strip_prefix(&circle.alert.id);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        })?;
    Some(format!("{}+{}", found.alert.id, found.failures))
}

fn standing(circle: Circle, dismissed: &BTreeSet<String>) -> Option<StallAlert> {
    let Circle {
        mut alert,
        failures,
    } = circle;
    let seen: Vec<u32> = dismissed
        .iter()
        .filter_map(|d| d.strip_prefix(&alert.id)?.strip_prefix('+')?.parse().ok())
        .collect();
    if let Some(last) = seen.iter().max() {
        if failures < last + RETURNS_AFTER {
            return None;
        }
        alert.id = format!("{}.{}", alert.id, seen.len() + 1);
    }
    Some(alert)
}

fn at_work<'a>(
    state: &'a ExecutionState,
    thresholds: &StallThresholds,
) -> impl Iterator<Item = (&'a String, &'a AgentWork)> {
    let on = thresholds.goes_in_circles && may_stall(state);
    let live = move |id: &String| on && state.agents.get(id).is_some_and(|a| a.status.is_live());
    state.work.agents.iter().filter(move |(id, _)| live(id))
}

/// The situations of one agent, all of the same cause: the first cause that applies.
fn of_agent(
    execution: &ExecutionId,
    state: &ExecutionState,
    thresholds: &StallThresholds,
    agent: &str,
    work: &AgentWork,
) -> Vec<Circle> {
    let circle = |cause, (seq, since): (u64, Timestamp), failures, details| Circle {
        alert: StallAlert {
            id: format!(
                "{execution}:{}:{agent}:{seq}",
                StallRule::GoesInCircles.as_str()
            ),
            rule: StallRule::GoesInCircles,
            step: state.agents.get(agent).map(|a| a.step.clone()),
            agent: Some(agent.to_owned()),
            since,
            details: StallDetails {
                cause: Some(cause),
                ..details
            },
        },
        failures,
    };
    let mut checks: Vec<_> = work
        .failing
        .iter()
        .filter(|f| fails(f, thresholds))
        .collect();
    checks.sort_by_key(|f| (std::cmp::Reverse(f.count), f.first_seq));
    if !checks.is_empty() {
        let same = checks.into_iter().map(|f| {
            let details = StallDetails {
                count: Some(f.count),
                attempts: f.attempts.clone(),
                subject: Some(f.name.clone()),
                ..StallDetails::default()
            };
            let from = (f.first_seq, f.first_at);
            circle(CirclesCause::SameCheck, from, f.count, details)
        });
        return same.collect();
    }
    let mut files: Vec<_> = work
        .rewritten
        .iter()
        .filter(|f| comes_back(f, thresholds))
        .collect();
    files.sort_by_key(|f| (std::cmp::Reverse(f.writes), f.first_seq));
    if !files.is_empty() {
        let same = files.into_iter().map(|f| {
            let attempts = work.failures.iter().filter(|a| a.at >= f.first_at);
            let details = StallDetails {
                count: Some(f.writes),
                attempts: attempts.cloned().collect(),
                subject: Some(f.path.clone()),
                ..StallDetails::default()
            };
            let from = (f.first_seq, f.first_at);
            circle(CirclesCause::SameFile, from, f.failures, details)
        });
        return same.collect();
    }
    let result = last_result(state, agent);
    let since: Vec<_> = work
        .compactions
        .iter()
        .filter(|c| result.is_none_or(|at| c.at > at))
        .collect();
    let count = since.len() as u32;
    let Some(first) = since.first().filter(|_| count >= thresholds.compactions) else {
        return Vec::new();
    };
    let last = &since[since.len().saturating_sub(MAX_ATTEMPTS)..];
    let details = StallDetails {
        count: Some(count),
        attempts: last
            .iter()
            .map(|c| StallAttempt {
                at: c.at,
                text: String::new(),
                files: Vec::new(),
            })
            .collect(),
        ..StallDetails::default()
    };
    let from = (first.seq, first.at);
    vec![circle(CirclesCause::Compactions, from, count, details)]
}

/// The last thing `agent` or those it created got done.
fn last_result(state: &ExecutionState, agent: &str) -> Option<Timestamp> {
    let below = state
        .agents
        .iter()
        .filter(|(id, _)| state.is_below(id, agent));
    below
        .flat_map(|(id, track)| {
            let passed = state.work.agents.get(id).and_then(|w| w.passed_at);
            [track.pulse.outcome_at, passed]
        })
        .flatten()
        .max()
}

#[cfg(test)]
mod tests;
