//! Journal events read as log lines.

use super::*;
use honeypot_core::{EventEnvelope, ExecutionEvent, HumanRequestKind, RepoEdits, StepState};
use honeypot_i18n::trf;
use serde_json::Value;

pub(super) fn tool_kind(tool: &str) -> LogKind {
    let lower = tool.to_ascii_lowercase();
    if lower.starts_with("mcp") {
        LogKind::Mcp
    } else if matches!(
        lower.as_str(),
        "bash" | "powershell" | "shell" | "run_check" | "exec"
    ) {
        LogKind::Command
    } else if [
        "write",
        "edit",
        "multiedit",
        "notebookedit",
        "write_artifact",
    ]
    .contains(&lower.as_str())
    {
        LogKind::Write
    } else {
        LogKind::Read
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let mut out: String = line.chars().take(200).collect();
    if line.chars().count() > 200 || text.lines().filter(|l| !l.trim().is_empty()).count() > 1 {
        out.push('…');
    }
    out
}

/// The translation of `{prefix}{value}` (the prefix ends with a dot); the value itself when the
/// catalogue does not know it.
pub(super) fn label(prefix: &str, value: &str) -> String {
    let key = format!("{prefix}{value}");
    let text = trf(&key, &[]).to_string();
    if text == key { value.to_owned() } else { text }
}

fn snake<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// One log line for a journal event; `None` for events the log does not show.
pub fn log_entry(envelope: &EventEnvelope<ExecutionEvent>) -> Option<LogEntry> {
    let time = clock(envelope.ts);
    let mut step: Option<String> = None;
    let mut who: Option<String> = None;
    let mut fact = LogFact::None;
    let (kind, text) = match &envelope.event {
        ExecutionEvent::ToolCall {
            step: s,
            agent,
            tool,
            input,
            ..
        } => {
            step = Some(s.to_string());
            who = Some(agent.clone());
            let summary = input_summary(Some(input));
            let kind = tool_kind(tool);
            fact = match kind {
                LogKind::Write if tool != "write_artifact" => LogFact::Wrote(summary.clone()),
                LogKind::Command => LogFact::Ran(summary.clone()),
                _ => LogFact::None,
            };
            let text = if summary.is_empty() {
                tool.clone()
            } else {
                format!("{tool}  {summary}")
            };
            (kind, text)
        }
        ExecutionEvent::ToolResult {
            step: s,
            agent,
            output,
            is_error,
            ..
        } => {
            let output = output_text(output);
            let tests = crate::facts::test_counts(&output);
            if !is_error && tests.is_none() {
                return None;
            }
            step = Some(s.to_string());
            who = Some(agent.clone());
            fact = match tests {
                Some((passed, failed)) => LogFact::Tests { passed, failed },
                None => LogFact::Error,
            };
            (LogKind::Command, format!("→ {}", first_line(&output)))
        }
        ExecutionEvent::AgentMessage {
            step: s,
            agent,
            text,
            ..
        } => {
            step = Some(s.to_string());
            who = Some(agent.clone());
            fact = LogFact::Message;
            (LogKind::Message, first_line(text))
        }
        ExecutionEvent::StepStateChanged {
            step: s,
            state,
            reason,
        } => {
            step = Some(s.to_string());
            fact = match state {
                StepState::Succeeded => LogFact::StepSucceeded,
                StepState::Failed => LogFact::StepFailed,
                _ => LogFact::None,
            };
            let mut text = format!("{s} → {}", label("ui.log.step_state.", &snake(state)));
            if let Some(reason) = reason.as_deref().filter(|r| !r.is_empty()) {
                text.push_str(&format!(" ({reason})"));
            }
            (LogKind::Event, text)
        }
        ExecutionEvent::StatusChanged { status, reason } => {
            let mut text = format!("→ {}", label("cli.exec_status.", &snake(status)));
            if let Some(reason) = reason.as_deref().filter(|r| !r.is_empty()) {
                text.push_str(&format!(" ({reason})"));
            }
            (LogKind::Event, text)
        }
        ExecutionEvent::ArtifactWritten { step: s, name } => {
            step = Some(s.to_string());
            fact = LogFact::Artifact(name.clone());
            (LogKind::Write, format!("{s} · {name}"))
        }
        ExecutionEvent::Checkpoint { step: s, repo, .. } => {
            step = Some(s.to_string());
            fact = LogFact::Checkpoint;
            let text = trf(
                "ui.log.checkpoint",
                &[("step", s.to_string()), ("repo", repo.to_string())],
            );
            (LogKind::Event, text.to_string())
        }
        ExecutionEvent::PermissionRequested {
            step: s,
            agent,
            tool,
            input,
            ..
        } => {
            step = Some(s.to_string());
            who = Some(agent.clone());
            fact = LogFact::Permission;
            (
                LogKind::Event,
                format!("? {tool}  {}", input_summary(Some(input))),
            )
        }
        ExecutionEvent::HumanRequested {
            step: s,
            kind,
            prompt,
            ..
        } => {
            step = Some(s.to_string());
            fact = match kind {
                HumanRequestKind::Review => LogFact::Review,
                _ => LogFact::Question,
            };
            (LogKind::Event, format!("{s} ? {}", first_line(prompt)))
        }
        ExecutionEvent::HumanAnswered { answer, .. } => {
            fact = LogFact::Answered;
            (LogKind::You, label("ui.log.answer.", &snake_kind(answer)))
        }
        ExecutionEvent::PermissionAnswered { decision, .. } => {
            fact = LogFact::Answered;
            (LogKind::You, label("ui.log.decision.", &snake(decision)))
        }
        ExecutionEvent::Rewound { to, .. } => (
            LogKind::You,
            trf("ui.log.rewound", &[("step", to.to_string())]).to_string(),
        ),
        ExecutionEvent::HandEdits(edits) if edits.repos.is_empty() => return None,
        ExecutionEvent::HandEdits(edits) => {
            step = Some(edits.step.to_string());
            let files: u32 = edits.repos.iter().map(RepoEdits::file_count).sum();
            let commits: u32 = edits.repos.iter().map(RepoEdits::commit_count).sum();
            (
                LogKind::You,
                trf(
                    "ui.log.hand_edits",
                    &[
                        ("files", files.to_string()),
                        ("commits", commits.to_string()),
                    ],
                )
                .to_string(),
            )
        }
        ExecutionEvent::RequestsWithdrawn { requests, .. } => (
            LogKind::Event,
            trf("ui.log.withdrawn", &[("n", requests.len().to_string())]).to_string(),
        ),
        ExecutionEvent::HumanMessage {
            agent,
            text,
            attachments,
            ..
        } => {
            fact = LogFact::Instruction;
            let mut line = format!("→ {agent}: {}", first_line(text));
            if !attachments.is_empty() {
                line.push_str(&format!(
                    " ({})",
                    trf("ui.chats.images", &[("n", attachments.len().to_string())])
                ));
            }
            (LogKind::You, line)
        }
        ExecutionEvent::AgentError {
            step: s,
            agent,
            message,
            ..
        } => {
            step = Some(s.to_string());
            who = Some(agent.clone());
            fact = LogFact::Error;
            (
                LogKind::Event,
                trf("ui.log.agent_error", &[("why", first_line(message))]).to_string(),
            )
        }
        ExecutionEvent::Started { .. }
        | ExecutionEvent::CheckpointRestored { .. }
        | ExecutionEvent::WorkspacePrepared { .. }
        | ExecutionEvent::WorktreeCreated { .. }
        | ExecutionEvent::WorktreeRemoved { .. }
        | ExecutionEvent::WorktreeIntegrated { .. }
        | ExecutionEvent::AgentMailSent(_)
        | ExecutionEvent::AgentMailSettled { .. }
        | ExecutionEvent::AgentMailOverdue { .. }
        | ExecutionEvent::AgentRegistered { .. }
        | ExecutionEvent::AgentStatusChanged { .. }
        | ExecutionEvent::AgentProgress { .. }
        | ExecutionEvent::AgentRenamed { .. }
        | ExecutionEvent::AgentPlanReset { .. }
        | ExecutionEvent::AgentPlanFinished { .. }
        | ExecutionEvent::AgentReminded { .. }
        | ExecutionEvent::AgentSessionStarted { .. }
        | ExecutionEvent::HarnessSessionId { .. }
        | ExecutionEvent::HumanMessageDelivered { .. }
        | ExecutionEvent::HumanMessageEdited { .. }
        | ExecutionEvent::HumanMessageRemoved { .. }
        | ExecutionEvent::AgentTurnStopped { .. }
        | ExecutionEvent::AgentSettingsChanged { .. }
        | ExecutionEvent::AgentContext { .. }
        | ExecutionEvent::ConversationCompacted { .. }
        | ExecutionEvent::BackgroundCommandChanged(_)
        | ExecutionEvent::AgentSignedOut { .. }
        | ExecutionEvent::AccountSwitched(_)
        | ExecutionEvent::AgentOutOfCredit(_)
        | ExecutionEvent::AgentImages { .. }
        | ExecutionEvent::TaskUpdate(_)
        | ExecutionEvent::GateOpened(_)
        | ExecutionEvent::GateAnswered(_)
        | ExecutionEvent::PointMarked(_)
        | ExecutionEvent::Team(_)
        | ExecutionEvent::ReplySuggested(_)
        | ExecutionEvent::AgentTurnCompleted { .. } => {
            return None;
        }
    };
    Some(LogEntry {
        time,
        kind,
        text: text.trim_end().to_owned(),
        step,
        agent: who,
        fact,
    })
}

/// The text of a tool result: a string, or the usual `output` / `stdout` / `content` fields.
fn output_text(output: &Value) -> String {
    match output {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => ["output", "stdout", "content", "text"]
            .iter()
            .find_map(|k| other.get(k).and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| other.to_string()),
    }
}

fn snake_kind<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.get("kind").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default()
}
