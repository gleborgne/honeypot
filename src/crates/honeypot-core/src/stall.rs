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
mod tests {
    use serde_json::json;

    use super::*;
    use crate::event::{EventEnvelope, EventPayload, ExecutionEvent, HumanRequestKind};
    use crate::projection::Projection;
    use crate::{AgentRole, ExecutionStatus};

    const T0: i64 = 1_800_000_000;

    /// Events at chosen times (seconds after `T0`).
    struct Journal {
        events: Vec<EventEnvelope<ExecutionEvent>>,
    }

    impl Journal {
        fn new() -> Self {
            Self { events: Vec::new() }
        }

        fn at(&mut self, secs: i64, event: ExecutionEvent) -> &mut Self {
            self.events.push(EventEnvelope {
                v: ExecutionEvent::SCHEMA_VERSION,
                seq: self.events.len() as u64 + 1,
                ts: Timestamp::from_second(T0 + secs).unwrap(),
                event,
            });
            self
        }

        fn state(&self) -> ExecutionState {
            ExecutionState::replay(&self.events)
        }

        fn alerts(&self, now_secs: i64) -> Vec<StallAlert> {
            stall_alerts(
                &ExecutionId::from("e1"),
                &self.state(),
                Timestamp::from_second(T0 + now_secs).unwrap(),
                &StallThresholds::default(),
            )
        }

        fn rules(&self, now_secs: i64) -> Vec<StallRule> {
            self.alerts(now_secs).iter().map(|a| a.rule).collect()
        }
    }

    fn config() -> Value {
        json!({ "root": { "steps": [
            { "id": "spec", "type": "agent", "agent": { "name": "analyst" } },
            { "id": "build", "type": "action", "action": "run_checks" },
            { "id": "fix", "type": "loop", "max_iterations": 3,
              "until": [{ "verdict": { "from": "reviewer", "equals": "approved" } }],
              "steps": [
                { "id": "dev", "type": "agent", "agent": { "name": "dev" } },
                { "id": "review", "type": "agent", "agent": { "name": "reviewer" } }
              ] },
            { "id": "repeat", "type": "loop", "max_iterations": 2, "until": [],
              "steps": [{ "id": "again", "type": "agent", "agent": { "name": "dev" } }] },
            { "id": "sub", "type": "orchestration", "scope": { "steps": [
                { "id": "lead", "type": "supervised", "supervisor": { "name": "boss" } }
            ] } }
        ] } })
    }

    fn started() -> ExecutionEvent {
        ExecutionEvent::Started {
            task: "t".into(),
            resolved_config: config(),
        }
    }

    fn status(status: ExecutionStatus) -> ExecutionEvent {
        ExecutionEvent::StatusChanged {
            status,
            reason: None,
        }
    }

    fn step(id: &str, state: StepState, reason: Option<&str>) -> ExecutionEvent {
        ExecutionEvent::StepStateChanged {
            step: id.into(),
            state,
            reason: reason.map(str::to_owned),
        }
    }

    fn register(step: &str, agent: &str, name: &str) -> ExecutionEvent {
        ExecutionEvent::AgentRegistered {
            step: step.into(),
            agent: agent.into(),
            name: name.into(),
            role: AgentRole::StepAgent,
            repo: None,
            parent: None,
            label: None,
            worktree: None,
            key: None,
            prompt: None,
        }
    }

    fn agent_status(step: &str, agent: &str, status: AgentRunStatus) -> ExecutionEvent {
        ExecutionEvent::AgentStatusChanged {
            step: step.into(),
            agent: agent.into(),
            status,
        }
    }

    fn call(step: &str, id: &str, tool: &str) -> ExecutionEvent {
        ExecutionEvent::ToolCall {
            step: step.into(),
            agent: "dev-1".into(),
            tool: tool.into(),
            input: json!({}),
            call_id: Some(id.into()),
        }
    }

    fn result(step: &str, id: &str, output: Value, is_error: bool) -> ExecutionEvent {
        ExecutionEvent::ToolResult {
            step: step.into(),
            agent: "dev-1".into(),
            call_id: id.into(),
            output,
            is_error,
        }
    }

    /// An execution whose agent step `spec` runs, last event at 0 s.
    fn running_spec() -> Journal {
        let mut j = Journal::new();
        j.at(-10, started())
            .at(-9, status(ExecutionStatus::Running))
            .at(-8, step("spec", StepState::Running, None))
            .at(-7, register("spec", "analyst-1", "analyst"))
            .at(
                0,
                agent_status("spec", "analyst-1", AgentRunStatus::Running),
            );
        j
    }

    #[test]
    fn no_progress_fires_at_the_threshold_only() {
        let j = running_spec();
        assert!(j.alerts(20 * 60 - 1).is_empty());
        let alerts = j.alerts(25 * 60);
        assert_eq!(alerts.len(), 1);
        let alert = &alerts[0];
        assert_eq!(alert.rule, StallRule::NoProgress);
        assert_eq!(alert.id, "e1:no_progress:5");
        assert_eq!(alert.step, Some(StepId::from("spec")));
        assert_eq!(alert.agent.as_deref(), Some("analyst"));
        assert_eq!(alert.since, Timestamp::from_second(T0).unwrap());
        assert_eq!(alert.details.minutes, Some(25));
        assert_eq!(alert.details.count, None);
    }

    #[test]
    fn progress_gives_a_new_no_progress_id() {
        let mut j = running_spec();
        let first = j.alerts(25 * 60)[0].id.clone();
        j.at(26 * 60, call("spec", "c1", "Read"));
        assert!(j.alerts(30 * 60).is_empty(), "progress clears it");
        let again = j.alerts(50 * 60);
        assert_eq!(again.len(), 1);
        assert_ne!(again[0].id, first);
    }

    #[test]
    fn no_progress_skips_waits_queues_pauses_and_actions() {
        // A question to the human.
        let mut j = running_spec();
        j.at(
            1,
            ExecutionEvent::HumanRequested {
                request: "r".into(),
                step: "spec".into(),
                kind: HumanRequestKind::AskHuman,
                prompt: "?".into(),
                agent: None,
                options: Vec::new(),
            },
        );
        assert!(j.rules(60 * 60).is_empty());

        // Paused for quota, paused by the human, queued.
        for s in [
            ExecutionStatus::PausedQuota,
            ExecutionStatus::Paused,
            ExecutionStatus::Queued,
            ExecutionStatus::Interrupted,
        ] {
            let mut j = running_spec();
            j.at(1, status(s));
            assert!(j.rules(60 * 60).is_empty(), "{s:?}");
        }

        // The agent waits for a scheduler slot.
        let mut j = running_spec();
        j.at(1, agent_status("spec", "analyst-1", AgentRunStatus::Queued));
        assert!(j.rules(60 * 60).is_empty());

        // A `run_checks` action runs.
        let mut j = Journal::new();
        j.at(0, started())
            .at(0, status(ExecutionStatus::Running))
            .at(0, step("build", StepState::Running, None));
        assert!(j.rules(60 * 60).is_empty());

        // A finished execution.
        let mut j = running_spec();
        j.at(1, status(ExecutionStatus::Failed));
        assert!(j.rules(60 * 60).is_empty());
    }

    #[test]
    fn no_progress_sees_a_supervised_step_of_a_sub_orchestration() {
        let mut j = Journal::new();
        j.at(0, started())
            .at(0, status(ExecutionStatus::Running))
            .at(0, step("sub", StepState::Running, None))
            .at(0, step("sub.lead", StepState::Running, None));
        let alerts = j.alerts(21 * 60);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].step, Some(StepId::from("sub.lead")));
        assert_eq!(alerts[0].agent.as_deref(), Some("boss"));
    }

    fn failing_test() -> Value {
        json!("Exit code 101\ntest export::pdf_tables ... FAILED (0.42s)\nthread panicked")
    }

    #[test]
    fn repeated_error_counts_across_successes() {
        let mut j = running_spec();
        j.at(1, call("spec", "c1", "Bash"))
            .at(2, result("spec", "c1", failing_test(), true))
            .at(3, call("spec", "c2", "Edit"))
            .at(4, result("spec", "c2", json!("ok"), false))
            .at(5, call("spec", "c3", "Bash"))
            .at(
                6,
                result(
                    "spec",
                    "c3",
                    json!("Exit code 101\ntest export::pdf_tables ... FAILED (1.07s)"),
                    true,
                ),
            );
        assert!(!j.rules(10).contains(&StallRule::RepeatedError));
        j.at(7, call("spec", "c4", "Bash"))
            .at(8, result("spec", "c4", failing_test(), true));
        let alerts = j.alerts(10);
        let alert = alerts
            .iter()
            .find(|a| a.rule == StallRule::RepeatedError)
            .expect("repeated error");
        assert_eq!(alert.id, "e1:repeated_error:7");
        assert_eq!(alert.since, Timestamp::from_second(T0 + 2).unwrap());
        assert_eq!(alert.details.count, Some(3));
        assert_eq!(alert.agent.as_deref(), Some("dev-1"));
        assert!(alert.details.error.as_deref().unwrap().contains("FAILED"));
        // A fourth time: same alert, higher count.
        j.at(9, call("spec", "c5", "Bash"))
            .at(10, result("spec", "c5", failing_test(), true));
        let alerts = j.alerts(11);
        assert_eq!(alerts[0].id, "e1:repeated_error:7");
        assert_eq!(alerts[0].details.count, Some(4));
    }

    #[test]
    fn repeated_error_resets_when_the_step_runs_again_or_ends() {
        let mut j = running_spec();
        for (n, t) in (1..=3).zip([1, 3, 5]) {
            let id = format!("c{n}");
            j.at(t, call("spec", &id, "Bash"))
                .at(t + 1, result("spec", &id, failing_test(), true));
        }
        assert_eq!(j.rules(10), vec![StallRule::RepeatedError]);
        let mut ended = Journal {
            events: j.events.clone(),
        };
        ended.at(11, step("spec", StepState::Succeeded, None));
        assert!(ended.rules(12).is_empty());
        // Failed, then retried: a new run counts from zero.
        j.at(11, step("spec", StepState::Failed, Some("boom")))
            .at(12, step("spec", StepState::Running, None))
            .at(13, call("spec", "c9", "Bash"))
            .at(14, result("spec", "c9", failing_test(), true));
        assert!(j.rules(15).is_empty());
    }

    #[test]
    fn different_errors_and_tools_do_not_add_up() {
        let mut j = running_spec();
        let outputs = [
            ("Bash", json!("error: cannot find value `x` in this scope")),
            ("Bash", json!("error: mismatched types")),
            ("Edit", json!("error: cannot find value `x` in this scope")),
        ];
        for (n, (tool, out)) in outputs.into_iter().enumerate() {
            let id = format!("c{n}");
            j.at(n as i64 * 2 + 1, call("spec", &id, tool))
                .at(n as i64 * 2 + 2, result("spec", &id, out, true));
        }
        assert!(j.rules(10).is_empty());
    }

    #[test]
    fn signatures_ignore_numbers_spacing_case_and_hashes() {
        let a = error_signature(
            "Bash",
            &json!("Exit code 1\n  Error:  Timeout after 30s in worker 0x7ffd12ab"),
        );
        let b = error_signature(
            "Bash",
            &json!("exit code 2\nerror: timeout   after 45s in worker 0x1a2b3c4d"),
        );
        assert_eq!(a, b);
        assert_eq!(a, "Bash|error: timeout after s in worker");
        assert_ne!(
            a,
            error_signature("Read", &json!("Error: Timeout after 30s"))
        );
        assert_ne!(a, error_signature("Bash", &json!("error: file not found")));
        // Content blocks and objects.
        assert_eq!(
            error_signature("X", &json!([{ "type": "text", "text": "Boom 12" }])),
            "X|boom"
        );
        assert_eq!(
            error_signature("X", &json!({ "error": "Boom 3" })),
            "X|boom"
        );
        // Long lines are cut.
        let long = "x".repeat(1000);
        assert_eq!(
            error_signature("X", &json!(long)).chars().count(),
            "X|".len() + SIGNATURE_CHARS
        );
        // The excerpt keeps the original text, shortened.
        let excerpt = error_excerpt(&json!(format!("  Error 42\n{long}")));
        assert!(excerpt.starts_with("Error 42"));
        assert_eq!(excerpt.chars().count(), ERROR_EXCERPT_CHARS);
    }

    fn loop_journal() -> Journal {
        let mut j = Journal::new();
        j.at(0, started())
            .at(0, status(ExecutionStatus::Running))
            .at(0, step("fix", StepState::Running, None))
            .at(1, step("fix", StepState::Running, Some("iteration 1")))
            .at(2, step("dev", StepState::Running, None))
            .at(3, step("dev", StepState::Succeeded, None))
            .at(4, step("fix", StepState::Running, Some("iteration 2")));
        j
    }

    #[test]
    fn loop_near_max_fires_on_the_last_iteration() {
        let mut j = loop_journal();
        assert!(!j.rules(5).contains(&StallRule::LoopNearMax));
        j.at(10, step("fix", StepState::Running, Some("iteration 3")));
        let alerts = j.alerts(11);
        let alert = alerts
            .iter()
            .find(|a| a.rule == StallRule::LoopNearMax)
            .expect("loop alert");
        assert_eq!(alert.id, "e1:loop_near_max:8");
        assert_eq!(alert.step, Some(StepId::from("fix")));
        assert_eq!(alert.details.iteration, Some(3));
        assert_eq!(alert.details.max_iterations, Some(3));
        assert_eq!(alert.since, Timestamp::from_second(T0 + 10).unwrap());

        // An approved verdict during that iteration clears it.
        let mut approved = Journal {
            events: j.events.clone(),
        };
        approved.at(
            12,
            ExecutionEvent::ToolCall {
                step: "review".into(),
                agent: "reviewer-1".into(),
                tool: "mcp__honeypot__submit_verdict".into(),
                input: json!({ "verdict": "approved" }),
                call_id: Some("v".into()),
            },
        );
        assert!(!approved.rules(13).contains(&StallRule::LoopNearMax));

        // Waiting for the human at the maximum: no more alert. Turned off: none either.
        let mut waiting = Journal {
            events: j.events.clone(),
        };
        waiting.at(20, step("fix", StepState::WaitingHuman, None));
        assert!(waiting.rules(21).is_empty());
        let off = stall_alerts(
            &ExecutionId::from("e1"),
            &j.state(),
            Timestamp::from_second(T0 + 11).unwrap(),
            &StallThresholds {
                loop_near_max: false,
                ..StallThresholds::default()
            },
        );
        assert!(off.iter().all(|a| a.rule != StallRule::LoopNearMax));
    }

    #[test]
    fn an_approval_before_the_last_iteration_does_not_count() {
        let mut j = loop_journal();
        j.at(
            5,
            ExecutionEvent::ToolCall {
                step: "review".into(),
                agent: "reviewer-1".into(),
                tool: "submit_verdict".into(),
                input: json!({ "verdict": "approved" }),
                call_id: None,
            },
        )
        .at(10, step("fix", StepState::Running, Some("iteration 3")));
        assert!(j.rules(11).contains(&StallRule::LoopNearMax));
    }

    #[test]
    fn a_plain_repetition_never_fires() {
        let mut j = Journal::new();
        j.at(0, started())
            .at(0, status(ExecutionStatus::Running))
            .at(0, step("repeat", StepState::Running, None))
            .at(1, step("repeat", StepState::Running, Some("iteration 2")));
        assert!(!j.rules(2).contains(&StallRule::LoopNearMax));
    }

    #[test]
    fn overdue_after_the_given_hours() {
        let at = Timestamp::from_second(T0).unwrap();
        assert!(!is_overdue(
            at,
            Timestamp::from_second(T0 + 4 * 3600 - 1).unwrap(),
            4
        ));
        assert!(is_overdue(
            at,
            Timestamp::from_second(T0 + 4 * 3600).unwrap(),
            4
        ));
    }

    #[test]
    fn a_state_without_the_new_fields_still_loads() {
        let mut value = serde_json::to_value(running_spec().state()).unwrap();
        let map = value.as_object_mut().unwrap();
        for key in ["last_seq", "agents", "step_runs", "last_approved_seq"] {
            map.remove(key);
        }
        let state: ExecutionState = serde_json::from_value(value).unwrap();
        assert_eq!(state.last_seq, 0);
        assert!(state.step_runs.is_empty());
    }
}
