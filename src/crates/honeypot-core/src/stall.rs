//! Stall rules (spec §17, "Règles de blocage (sans LLM)").
//!
//! Pure functions over an [`ExecutionState`] and the current time: no I/O, no clock. The
//! service evaluates them on the live executions and shows the result as inbox alerts.
//!
//! - **no progress**: an agent (or supervised) step runs, the execution is not waiting for
//!   anything, and no journal event came for `no_progress_minutes`;
//! - **repeated error**: the same tool error `repeated_error_count` times in the current run
//!   of a step, whatever succeeded in between;
//! - **loop near max**: a loop with exit conditions and `max_iterations >= 2` runs its last
//!   allowed iteration and no `approved` verdict came during it.
//!
//! An alert id stays the same while the situation lasts and changes when it starts again
//! (it holds the sequence number of the event that began the situation), so a dismissed
//! alert comes back only for a new occurrence.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::projection::ExecutionState;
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
}

impl Default for StallThresholds {
    fn default() -> Self {
        Self {
            no_progress_minutes: 20,
            repeated_error_count: 3,
            loop_near_max: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StallRule {
    NoProgress,
    RepeatedError,
    LoopNearMax,
}

impl StallRule {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoProgress => "no_progress",
            Self::RepeatedError => "repeated_error",
            Self::LoopNearMax => "loop_near_max",
        }
    }
}

/// What the alert shows; only the keys of its rule are set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StallDetails {
    /// `no_progress`: minutes without a journal event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u64>,
    /// `repeated_error`: how many times the error came.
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
}

/// A rule that fires on an execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StallAlert {
    /// `{execution}:{rule}:{seq}`: stable while the situation lasts.
    pub id: String,
    pub rule: StallRule,
    pub step: Option<StepId>,
    /// Agent definition name, when known.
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
    if let Some(alert) = no_progress(execution, state, &running, now, thresholds) {
        out.push(alert);
    }
    out.extend(repeated_errors(execution, state, &running, thresholds));
    if thresholds.loop_near_max {
        out.extend(loops_near_max(execution, state, &running));
    }
    out
}

fn no_progress(
    execution: &ExecutionId,
    state: &ExecutionState,
    running: &[(&StepId, Option<&StepInfo>)],
    now: Timestamp,
    thresholds: &StallThresholds,
) -> Option<StallAlert> {
    // Waiting for a human, queued, paused (quota or human), interrupted: not stuck.
    if state.status() != ExecutionStatus::Running {
        return None;
    }
    fn kind(info: Option<&StepInfo>) -> &str {
        info.map(|i| i.kind.as_str()).unwrap_or_default()
    }
    // A command or checks may run silently for long: that is no sign of a stall.
    if running.iter().any(|(_, info)| kind(*info) == "action") {
        return None;
    }
    let (step, info) = running
        .iter()
        .find(|(_, info)| matches!(kind(*info), "agent" | "supervised"))?;
    // Its agents wait for a scheduler slot: the scheduler holds it, not the agent.
    let mut agents = state
        .agents
        .values()
        .filter(|a| a.step == **step)
        .peekable();
    if agents.peek().is_some() && !agents.any(|a| a.status == AgentRunStatus::Running) {
        return None;
    }
    let since = state.updated_at?;
    let idle = now.duration_since(since).as_secs();
    let limit = i64::from(thresholds.no_progress_minutes) * 60;
    if idle < limit {
        return None;
    }
    Some(StallAlert {
        id: alert_id(execution, StallRule::NoProgress, state.last_seq),
        rule: StallRule::NoProgress,
        step: Some((*step).clone()),
        agent: info.and_then(|i| i.agent.clone()),
        since,
        details: StallDetails {
            minutes: Some(u64::try_from(idle / 60).unwrap_or_default()),
            ..StallDetails::default()
        },
    })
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
            if group.count < thresholds.repeated_error_count {
                continue;
            }
            let agent = state
                .agents
                .get(&group.agent)
                .map_or_else(|| group.agent.clone(), |a| a.name.clone());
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
