//! The agents at work: their status, last activity, rows, and why none works.

use honeypot_client::*;
use honeypot_core::ExecutionStatus;
use honeypot_i18n::{tr, trf};

use super::{format_age_seconds, format_span, seconds_since};
use crate::palette as theme;

/// An agent silent for this long while it works is shown as idle (it may be stuck).
pub const LANE_IDLE_SECONDS: u64 = 5 * 60;

/// The last activity of a lane, as shown under its status.
#[derive(Debug, Clone, PartialEq)]
pub struct LaneActivity {
    /// "12 s ago", or "quiet for 7 min" when idle.
    pub text: String,
    /// Tooltip: the full sentence.
    pub tip: String,
    /// Working, but silent for [`LANE_IDLE_SECONDS`] or more.
    pub idle: bool,
}

pub fn lane_activity(lane: &LaneView, now: jiff::Timestamp) -> Option<LaneActivity> {
    let seconds = seconds_since(lane.last_activity?, now);
    let age = format_age_seconds(seconds);
    // Only an agent that should be working can be idle: one waiting (for a slot, an agent or
    // the human) or finished is silent on purpose.
    let working = matches!(
        lane.status,
        LaneStatus::Writing | LaneStatus::RunningTests | LaneStatus::Reading
    );
    let idle = working && seconds >= LANE_IDLE_SECONDS;
    let tip = trf("ui.lane.last_activity", &[("age", age.clone())]).to_string();
    if idle {
        let duration = format_span(seconds);
        Some(LaneActivity {
            text: trf("ui.lane.idle_for", &[("duration", duration.clone())]).to_string(),
            tip: format!(
                "{tip}\n{}",
                trf("ui.lane.idle_help", &[("duration", duration)])
            ),
            idle,
        })
    } else {
        Some(LaneActivity {
            text: age,
            tip,
            idle,
        })
    }
}

pub fn lane_status_text(status: &LaneStatus) -> (String, theme::Color) {
    match status {
        LaneStatus::WaitingFor(name) => (
            trf("ui.lane.waiting_for", &[("name", name.clone())]).to_string(),
            theme::TEXT_SUBTLE,
        ),
        LaneStatus::Writing => (tr("ui.lane.writing"), theme::WRITE),
        LaneStatus::RunningTests => (tr("ui.lane.running_tests"), theme::TEXT),
        LaneStatus::Finished => (tr("ui.lane.finished"), theme::SUCCESS),
        LaneStatus::Reading => (tr("ui.lane.reading"), theme::TEXT_SUBTLE),
    }
}

/// Why no agent works right now, in one line; `None` when the lanes should simply hide (the
/// execution ended, or agents do work).
pub fn idle_reason(exec: &ExecutionView, decisions: usize) -> Option<String> {
    if !exec.lanes.is_empty() {
        return None;
    }
    if let Some(queued) = exec.queue.first() {
        return Some(trf("ui.calm.idle.slot", &[("quota", queued.quota.clone())]).to_string());
    }
    match exec.status {
        ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview => {
            Some(tr("ui.calm.idle.decision"))
        }
        _ if decisions > 0 => Some(tr("ui.calm.idle.decision")),
        ExecutionStatus::Paused | ExecutionStatus::PausedQuota => Some(tr("ui.calm.idle.paused")),
        ExecutionStatus::Interrupted => Some(tr("ui.calm.idle.interrupted")),
        ExecutionStatus::Queued => Some(tr("ui.calm.idle.queued")),
        _ => None,
    }
}

/// One agent of the task screen: one row, no chart.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentRow {
    pub name: String,
    pub harness: String,
    /// What it does ("écrit", "attend dev-2") and its color token.
    pub state: (String, theme::Color),
    /// The file it last touched, from the log.
    pub file: Option<String>,
    /// "12 s ago", or "quiet for 7 min".
    pub activity: Option<LaneActivity>,
    pub finished: bool,
}

pub fn agent_rows(
    exec: &ExecutionView,
    entries: &[LogEntry],
    now: jiff::Timestamp,
) -> Vec<AgentRow> {
    exec.lanes
        .iter()
        .map(|lane| {
            let file = entries
                .iter()
                .rev()
                .filter(|e| e.agent.as_deref() == Some(lane.name.as_str()))
                .find_map(|e| match &e.fact {
                    LogFact::Wrote(path) => Some(path.clone()),
                    _ if e.kind == LogKind::Read => Some(e.text.clone()),
                    _ => None,
                })
                .map(|p| p.split("  ").next().unwrap_or(&p).to_owned());
            AgentRow {
                name: lane.name.clone(),
                harness: lane.harness.clone(),
                state: lane_status_text(&lane.status),
                file,
                activity: lane_activity(lane, now),
                finished: lane.status == LaneStatus::Finished,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
