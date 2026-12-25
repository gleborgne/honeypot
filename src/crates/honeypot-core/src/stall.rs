//! Stall rules (spec §17, "Règles de blocage (sans LLM)").
//!
//! Pure functions over an [`ExecutionState`] and the current time: no I/O, no clock. The
//! service evaluates them on the live executions and shows the result as inbox alerts.
//!
//! - **no progress**: a running agent waits for nothing known and did nothing for
//!   `no_progress_minutes`. Each agent has its own clock;
//! - **long action**: the same silence, while a tool it called still runs. It may be fine: the
//!   human only learns what takes so long;
//! - **repeated error**: the same tool error `repeated_error_count` times in the current run
//!   of a step, whatever succeeded in between;
//! - **loop near max**: a loop with exit conditions and `max_iterations >= 2` runs its last
//!   allowed iteration and no `approved` verdict came during it;
//! - **goes in circles**: an agent works and gets nowhere (see [`circles`]).
//!
//! An alert id stays the same while the situation lasts and changes when it starts again
//! (it holds the sequence number of the event that began the situation), so a dismissed
//! alert comes back only for a new occurrence.

mod circles;

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::projection::{ExecutionState, PendingKind};
use crate::{AgentRunStatus, ExecutionId, ExecutionStatus, StepId, StepState};

/// Longest error excerpt shown in an alert, in characters.
pub const ERROR_EXCERPT_CHARS: usize = 300;
/// Longest normalized error text in a signature, in characters.
const SIGNATURE_CHARS: usize = 200;

/// Thresholds of the rules (from the machine settings, `stall_alerts` block).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StallThresholds {
    pub no_progress_minutes: u32,
    pub repeated_error_count: u32,
    pub loop_near_max: bool,
    /// Turns on the rule; its other thresholds follow. To be set on real tasks.
    pub goes_in_circles: bool,
    /// Failures in a row of the same check.
    pub same_check_failures: u32,
    /// Writes of the same file, and the failed checks between them.
    pub same_file_writes: u32,
    pub same_file_failures: u32,
    /// Compactions of the same agent without a result in between.
    pub compactions: u32,
}

impl Default for StallThresholds {
    fn default() -> Self {
        Self {
            no_progress_minutes: 20,
            repeated_error_count: 3,
            loop_near_max: true,
            goes_in_circles: true,
            same_check_failures: 3,
            same_file_writes: 5,
            same_file_failures: 2,
            compactions: 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StallRule {
    NoProgress,
    LongAction,
    RepeatedError,
    LoopNearMax,
    /// It works, and gets nowhere.
    GoesInCircles,
}

/// What shows that an agent goes in circles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CirclesCause {
    /// The same check failed several times in a row.
    SameCheck,
    /// The same file is written again and again between checks that fail.
    SameFile,
    /// Its conversation was shortened twice without a result in between.
    Compactions,
}

/// One try of an agent that goes in circles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StallAttempt {
    pub at: Timestamp,
    /// What failed: the first useful line.
    pub text: String,
    /// What it changed just before.
    #[serde(default)]
    pub files: Vec<String>,
}

impl StallRule {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoProgress => "no_progress",
            Self::LongAction => "long_action",
            Self::RepeatedError => "repeated_error",
            Self::LoopNearMax => "loop_near_max",
            Self::GoesInCircles => "goes_in_circles",
        }
    }
}

/// What the alert shows; only the keys of its rule are set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StallDetails {
    /// `no_progress`, `long_action`: minutes without anything from the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u64>,
    /// `long_action`: the tool that runs and what it acts on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// `repeated_error`, `goes_in_circles`: how many times it came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// `repeated_error`: the first error text, shortened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// `loop_near_max`: the iteration that runs, and the limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iteration: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_iterations: Option<u32>,
    /// `goes_in_circles`: what shows it, and the last tries, oldest first (5 at most).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<CirclesCause>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attempts: Vec<StallAttempt>,
    /// `goes_in_circles`: the check or the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
}

/// A rule that fires on an execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StallAlert {
    /// `{execution}:{rule}:{seq}`, with the agent before `seq` for the rules on one agent:
    /// stable while the situation lasts.
    pub id: String,
    pub rule: StallRule,
    pub step: Option<StepId>,
    /// Running id of the agent, when known.
    pub agent: Option<String>,
    /// When the situation began.
    pub since: Timestamp,
    pub details: StallDetails,
}

/// What the frozen configuration says about one step (journal id).
#[derive(Debug, Clone, PartialEq, Eq)]
struct StepInfo {
    /// `agent`, `supervised`, `loop`, `action`, `human_gate`, `orchestration`.
    kind: String,
    agent: Option<String>,
    max_iterations: Option<u32>,
    /// A loop with exit conditions (a plain repetition just ends at its limit).
    has_until: bool,
}

/// Steps of the frozen configuration (`resolved_config` of `Started`) by journal id:
/// the steps of a loop keep their scope's prefix, those of a sub-orchestration get
/// `<step>.`.
fn step_index(config: &Value) -> BTreeMap<String, StepInfo> {
    fn walk(steps: &Value, prefix: &str, out: &mut BTreeMap<String, StepInfo>) {
        for step in steps.as_array().into_iter().flatten() {
            let Some(id) = step.get("id").and_then(Value::as_str) else {
                continue;
            };
            let kind = step
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let agent = step
                .get("agent")
                .or_else(|| step.get("supervisor"))
                .and_then(|a| a.get("name"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            let max_iterations = step
                .get("max_iterations")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok());
            let has_until = step
                .get("until")
                .and_then(Value::as_array)
                .is_some_and(|u| !u.is_empty());
            match kind.as_str() {
                "loop" => walk(&step["steps"], prefix, out),
                "orchestration" => walk(&step["scope"]["steps"], &format!("{prefix}{id}."), out),
                _ => {}
            }
            out.insert(
                format!("{prefix}{id}"),
                StepInfo {
                    kind,
                    agent,
                    max_iterations,
                    has_until,
                },
            );
        }
    }
    let mut out = BTreeMap::new();
    walk(&config["root"]["steps"], "", &mut out);
    out
}

fn alert_id(execution: &ExecutionId, rule: StallRule, seq: u64) -> String {
    format!("{execution}:{}:{seq}", rule.as_str())
}

/// The alerts of one execution at `now`. A finished execution has none.
pub fn stall_alerts(
    execution: &ExecutionId,
    state: &ExecutionState,
    now: Timestamp,
    thresholds: &StallThresholds,
) -> Vec<StallAlert> {
    standing_alerts(execution, state, now, thresholds, None)
}

/// The same without those the human dismissed: `dismissed` holds what [`dismissal`] gave.
pub fn standing_alerts(
    execution: &ExecutionId,
    state: &ExecutionState,
    now: Timestamp,
    thresholds: &StallThresholds,
    dismissed: Option<&BTreeSet<String>>,
) -> Vec<StallAlert> {
    if state.is_finished() {
        return Vec::new();
    }
    let index = step_index(&state.resolved_config);
    let running: Vec<(&StepId, Option<&StepInfo>)> = state
        .steps
        .iter()
        .filter(|(_, r)| r.state == StepState::Running)
        .map(|(id, _)| (id, index.get(id.as_str())))
        .collect();
    let mut out = Vec::new();
    out.extend(silences(execution, state, &running, now, thresholds));
    out.extend(repeated_errors(execution, state, &running, thresholds));
    if thresholds.loop_near_max {
        out.extend(loops_near_max(execution, state, &running));
    }
    let none = BTreeSet::new();
    let dismissed = dismissed.unwrap_or(&none);
    out.retain(|alert| !dismissed.contains(&alert.id));
    out.extend(circles::circles(execution, state, thresholds, dismissed));
    out
}

/// What the journal of the task keeps when the human dismisses the alert `id` of `execution`.
pub fn dismissal(
    execution: &ExecutionId,
    state: &ExecutionState,
    thresholds: &StallThresholds,
    id: &str,
) -> String {
    circles::dismissal(execution, state, thresholds, id).unwrap_or_else(|| id.to_owned())
}

/// Queued, paused (quota or human), interrupted: not stuck. A run that waits for the human still
/// has agents at work beside the one that asks.
fn may_stall(state: &ExecutionState) -> bool {
    matches!(
        state.lifecycle,
        ExecutionStatus::Running | ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview
    )
}

/// One alert per silent agent: what the others do changes nothing to its silence.
fn silences(
    execution: &ExecutionId,
    state: &ExecutionState,
    running: &[(&StepId, Option<&StepInfo>)],
    now: Timestamp,
    thresholds: &StallThresholds,
) -> Vec<StallAlert> {
    if !may_stall(state) {
        return Vec::new();
    }
    let limit = i64::from(thresholds.no_progress_minutes) * 60;
    let minutes = |since: Timestamp| {
        let idle = now.duration_since(since).as_secs();
        (idle >= limit).then(|| u64::try_from(idle / 60).unwrap_or_default())
    };
    let mut out = Vec::new();
    for (step, info) in running {
        // The run itself asks about this step.
        if state
            .pending
            .values()
            .any(|p| p.step == **step && matches!(p.kind, PendingKind::Human { agent: None, .. }))
        {
            continue;
        }
        let mut registered = false;
        for (id, track) in state.agents.iter().filter(|(_, a)| a.step == **step) {
            registered = true;
            // What it waits for shows elsewhere, with its own delay.
            if track.status != AgentRunStatus::Running || state.agent_wait(id).is_some() {
                continue;
            }
            let pulse = &track.pulse;
            let Some((seen, minutes)) = pulse.seen_at.and_then(|at| Some((at, minutes(at)?)))
            else {
                continue;
            };
            // A tool that still runs says why nothing comes: the last one it called.
            let (rule, seq, since, action) = match pulse.actions.last() {
                Some(action) => (
                    StallRule::LongAction,
                    action.seq,
                    action.started_at,
                    Some(match &action.target {
                        Some(target) => format!("{} {target}", action.tool),
                        None => action.tool.clone(),
                    }),
                ),
                None => (StallRule::NoProgress, pulse.seen_seq, seen, None),
            };
            out.push(StallAlert {
                id: format!("{execution}:{}:{id}:{seq}", rule.as_str()),
                rule,
                step: Some((*step).clone()),
                agent: Some(id.clone()),
                since,
                details: StallDetails {
                    minutes: Some(minutes),
                    action,
                    ..StallDetails::default()
                },
            });
        }
        // No agent came yet, in a step which needs one. A command may be silent for long.
        let needs_agent = info.is_some_and(|i| matches!(i.kind.as_str(), "agent" | "supervised"));
        if !registered
            && needs_agent
            && let Some(since) = state.updated_at
            && let Some(minutes) = minutes(since)
        {
            out.push(StallAlert {
                id: alert_id(execution, StallRule::NoProgress, state.last_seq),
                rule: StallRule::NoProgress,
                step: Some((*step).clone()),
                agent: None,
                since,
                details: StallDetails {
                    minutes: Some(minutes),
                    ..StallDetails::default()
                },
            });
        }
    }
    out
}

fn repeated_errors(
    execution: &ExecutionId,
    state: &ExecutionState,
    running: &[(&StepId, Option<&StepInfo>)],
    thresholds: &StallThresholds,
) -> Vec<StallAlert> {
    let mut out = Vec::new();
    for (step, _) in running {
        let Some(run) = state.step_runs.get(*step) else {
            continue;
        };
        for group in &run.errors {
            if group.count < thresholds.repeated_error_count
                || circles::judges(state, thresholds, group)
            {
                continue;
            }
            let agent = group.agent.clone();
            out.push(StallAlert {
                id: alert_id(execution, StallRule::RepeatedError, group.first_seq),
                rule: StallRule::RepeatedError,
                step: Some((*step).clone()),
                agent: (!agent.is_empty()).then_some(agent),
                since: group.first_at,
                details: StallDetails {
                    count: Some(group.count),
                    error: Some(group.excerpt.clone()),
                    ..StallDetails::default()
                },
            });
        }
    }
    out
}

fn loops_near_max(
    execution: &ExecutionId,
    state: &ExecutionState,
    running: &[(&StepId, Option<&StepInfo>)],
) -> Vec<StallAlert> {
    let mut out = Vec::new();
    for (step, info) in running {
        let Some(info) = info.filter(|i| i.kind == "loop" && i.has_until) else {
            continue;
        };
        let Some(max) = info.max_iterations.filter(|m| *m >= 2) else {
            continue;
        };
        let Some(run) = state.step_runs.get(*step) else {
            continue;
        };
        // Only the configured last iteration: past it, the human already chose "one more".
        if run.iteration != Some(max) {
            continue;
        }
        if state
            .last_approved_seq
            .is_some_and(|seq| seq > run.iteration_seq)
        {
            continue;
        }
        let Some(since) = run.iteration_at else {
            continue;
        };
        out.push(StallAlert {
            id: alert_id(execution, StallRule::LoopNearMax, run.iteration_seq),
            rule: StallRule::LoopNearMax,
            step: Some((*step).clone()),
            agent: None,
            since,
            details: StallDetails {
                iteration: Some(max),
                max_iterations: Some(max),
                ..StallDetails::default()
            },
        });
    }
    out
}

/// A human decision waits for more than `hours` ("attente humaine longue").
pub fn is_overdue(requested_at: Timestamp, now: Timestamp, hours: u32) -> bool {
    now.duration_since(requested_at).as_secs() >= i64::from(hours) * 3600
}

/// The text of a tool result: a string as is, content blocks (`[{"type": "text",
/// "text": …}]`) joined, an object's `error`, `message` or `output` field, else the JSON.
pub fn error_text(output: &Value) -> String {
    match output {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Array(items) => items
            .iter()
            .map(error_text)
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Object(map) => ["text", "error", "message", "output", "stderr", "content"]
            .iter()
            .find_map(|k| map.get(*k).map(error_text).filter(|t| !t.is_empty()))
            .unwrap_or_else(|| output.to_string()),
        other => other.to_string(),
    }
}

/// A line that says only that something failed (`Exit code 1`, `Error:`): no help to tell
/// two errors apart.
fn is_generic(line: &str) -> bool {
    let bare = line.trim_end_matches(':').trim();
    matches!(
        bare,
        "error" | "exit code" | "exit status" | "failed" | "command failed" | "stderr" | "stdout"
    )
}

/// One line, lowercase, digit runs and hexadecimal ids removed, whitespace collapsed.
fn normalize_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for word in line.split_whitespace() {
        let word = word.to_lowercase();
        // Hashes, addresses and ids (`0x7ffd…`, `a3f9c2e1`) change from one run to the next.
        let hexish = word.len() >= 8
            && word.chars().any(|c| c.is_ascii_digit())
            && word
                .trim_start_matches("0x")
                .chars()
                .all(|c| c.is_ascii_hexdigit());
        if hexish {
            continue;
        }
        let word: String = word.chars().filter(|c| !c.is_ascii_digit()).collect();
        if word.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&word);
    }
    out
}

/// What makes two tool errors "the same": the tool name and the first meaningful line of
/// the error, normalized (case, numbers, durations, hashes and spacing do not count),
/// cut to 200 characters.
pub fn error_signature(tool: &str, output: &Value) -> String {
    let text = error_text(output);
    let line = text
        .lines()
        .map(normalize_line)
        .find(|l| !l.is_empty() && !is_generic(l))
        .unwrap_or_default();
    let line: String = line.chars().take(SIGNATURE_CHARS).collect();
    format!("{tool}|{line}")
}

/// The error as shown in an alert: trimmed, at most [`ERROR_EXCERPT_CHARS`] characters.
pub fn error_excerpt(output: &Value) -> String {
    let text = error_text(output);
    let text = text.trim();
    if text.chars().count() <= ERROR_EXCERPT_CHARS {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(ERROR_EXCERPT_CHARS - 1).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests;
