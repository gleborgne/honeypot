//! Decisions, alerts and proposals of the inbox, verdicts and answers.

use super::*;
use crate::gate_words::review_words;
use honeypot_core::{RequestId, StepId, TaskId};
use honeypot_i18n::trf;
use jiff::Timestamp;
use serde_json::{Value, json};

/// Short text of a tool input: the command, the file, or the compact JSON.
pub fn input_summary(input: Option<&Value>) -> String {
    let Some(input) = input else {
        return String::new();
    };
    for key in ["command", "file_path", "path", "url", "pattern", "query"] {
        if let Some(text) = input.get(key).and_then(Value::as_str) {
            return text.to_owned();
        }
    }
    match input {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// "Report not provided: summary.md", when a gate shows files nobody wrote.
fn missing_note(names: &[String]) -> Option<String> {
    let count = ("n", names.len().to_string());
    let names_list = ("names", names.join(", "));
    (!names.is_empty()).then(|| trf("ui.review.missing", &[count, names_list]))
}

/// What a gate asks, then what it cannot show.
pub fn with_missing(prompt: String, names: &[String]) -> String {
    match missing_note(names) {
        Some(note) if prompt.trim().is_empty() => note,
        Some(note) => format!("{}\n\n{note}", prompt.trim_end()),
        None => prompt,
    }
}

pub fn decision(item: &ApiInboxItem, now: Timestamp) -> Decision {
    let p = &item.pending;
    let prompt = with_missing(p.prompt.clone().unwrap_or_default(), &p.missing);
    let body = match p.kind.as_str() {
        "permission" => DecisionBody::Permission {
            agent: p.agent.clone().unwrap_or_default(),
            command: {
                let tool = p.tool.clone().unwrap_or_default();
                let input = input_summary(p.input.as_ref());
                if input.is_empty() {
                    tool
                } else {
                    format!("{tool}: {input}")
                }
            },
            // Claude Code's tools carry a one-line `description` of what the call is for.
            reason: p
                .input
                .as_ref()
                .and_then(|i| i.get("description"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            tool: p.tool.clone().unwrap_or_default(),
            input: p.input.clone().unwrap_or(Value::Null),
        },
        "review" => DecisionBody::DiffReview {
            summary: with_missing(
                review_words(p.prompt.as_deref().unwrap_or_default()).to_owned(),
                &p.missing,
            ),
            files: 0,
            last_step: p.last_step,
            unchanged: item.unchanged,
            verdict: p.verdict.as_ref().and_then(verdict_view),
        },
        "step_failure" | "loop_max" => DecisionBody::StepFailure {
            agent: p.agent.clone(),
            error: prompt,
        },
        _ => DecisionBody::Question {
            text: prompt,
            options: p.options.clone(),
        },
    };
    Decision {
        id: p.request.clone(),
        execution: item.execution.clone(),
        task: item.task.clone(),
        task_title: item.task_title.clone().unwrap_or_default(),
        project: item.project.clone(),
        project_name: item.project_name.clone().unwrap_or_default(),
        step: p.step.clone(),
        minutes_ago: minutes_between(p.requested_at, now),
        asked_at: Some(p.requested_at),
        body,
        overdue: item.overdue,
        concierge_until: item.concierge_until,
        agent_at_work: item.agent_at_work,
    }
}

/// A stall alert as an inbox decision (its id is the alert id). `None` for a rule this client
/// does not know (a newer service): the card would say nothing useful.
pub fn alert_decision(item: &ApiAlert, now: Timestamp) -> Option<Decision> {
    let rule = match item.rule.as_str() {
        "no_progress" => StallRule::NoProgress,
        "long_action" => StallRule::LongAction,
        "repeated_error" => StallRule::RepeatedError,
        "loop_near_max" => StallRule::LoopNearMax,
        "goes_in_circles" => StallRule::GoesInCircles,
        _ => return None,
    };
    Some(Decision {
        id: RequestId::from(item.id.as_str()),
        execution: item.execution.clone(),
        task: item.task.clone(),
        task_title: item.task_title.clone().unwrap_or_default(),
        project: item.project.clone(),
        project_name: item.project_name.clone().unwrap_or_default(),
        step: item.step.clone().unwrap_or_else(|| StepId::from("")),
        minutes_ago: minutes_between(item.since, now),
        asked_at: Some(item.since),
        body: DecisionBody::StuckAlert {
            rule,
            agent: item.agent.clone().filter(|a| !a.is_empty()),
            details: StallDetails {
                minutes: item.details.minutes,
                action: item.details.action.clone(),
                count: item.details.count,
                error: item.details.error.clone(),
                iteration: item.details.iteration,
                max_iterations: item.details.max_iterations,
                cause: item.details.cause.as_deref().and_then(circles_cause),
                attempts: item.details.attempts.clone(),
                subject: item.details.subject.clone(),
            },
        },
        overdue: false,
        concierge_until: None,
        agent_at_work: false,
    })
}

/// `None` for a cause a newer service invented: the alert still says that it goes in circles.
fn circles_cause(name: &str) -> Option<CirclesCause> {
    serde_json::from_value(Value::String(name.to_owned())).ok()
}

/// A task proposal as an inbox decision (its id is the proposal id).
pub fn proposal_decision(item: &ApiProposalItem, now: Timestamp) -> Decision {
    Decision {
        id: RequestId::from(item.id.as_str()),
        execution: item.execution.clone(),
        task: item.task.clone().unwrap_or_else(|| TaskId::from("")),
        task_title: item.task_title.clone().unwrap_or_default(),
        project: item.project.clone(),
        project_name: item.project_name.clone().unwrap_or_default(),
        step: item.proposal.step.clone(),
        minutes_ago: minutes_between(item.proposed_at, now),
        asked_at: Some(item.proposed_at),
        body: DecisionBody::TaskProposal {
            title: item.proposal.title.clone(),
            description: item.proposal.description.clone(),
            criteria: item.proposal.success_criteria.clone(),
            proposed_by: item.proposal.proposed_by.clone(),
        },
        overdue: false,
        concierge_until: None,
        agent_at_work: false,
    }
}

/// The call that answers a proposal: its path and body. `None` for the other answers.
pub fn proposal_call(id: &RequestId, answer: &Answer) -> Option<(String, Value)> {
    let base = format!("/proposals/{}", id.as_str());
    match answer {
        Answer::AcceptProposal(edits) => Some((
            format!("{base}/accept"),
            json!({
                "title": edits.title,
                "description": edits.description,
                "success_criteria": edits.criteria,
            }),
        )),
        Answer::DismissProposal => Some((format!("{base}/dismiss"), json!({}))),
        _ => None,
    }
}

/// Reads the `verdict` artifact (JSON written by `submit_verdict`). `None` when it cannot be
/// understood: the screen then shows no verdict rather than a made-up one.
pub fn parse_verdict(json: &str) -> Option<VerdictView> {
    verdict_view(&serde_json::from_str(json).ok()?)
}

/// The same from the JSON the service sends with a pending review.
fn verdict_view(v: &Value) -> Option<VerdictView> {
    let kind = match v.get("verdict")?.as_str()? {
        "approved" => VerdictKind::Approved,
        "changes_requested" => VerdictKind::ChangesRequested,
        _ => return None,
    };
    let agent = v
        .get("agent")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let points = v
        .get("points")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| p.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let criteria = v
        .get("criteria")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    let met = c.get("met").and_then(Value::as_bool)?;
                    Some(CriterionView {
                        text: c.get("criterion")?.as_str()?.to_owned(),
                        proof: if met {
                            Proof::VerifiedBy(agent.clone())
                        } else {
                            Proof::NotMet(agent.clone())
                        },
                        checked: met,
                        comment: c
                            .get("comment")
                            .and_then(Value::as_str)
                            .filter(|t| !t.trim().is_empty())
                            .map(str::to_owned),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(VerdictView {
        kind,
        agent,
        points,
        criteria,
    })
}

/// The verdict the review screen shows: the one of the run, unless it approves a version of the
/// code that an agent changed since. The service then sends none with the pending review.
pub fn current_verdict(
    run: Option<VerdictView>,
    pending: Option<&ApiPending>,
) -> Option<VerdictView> {
    let outdated = pending.is_some_and(|p| p.verdict.is_none());
    run.filter(|v| !(outdated && v.kind == VerdictKind::Approved))
}

/// Name of the most recent `verdict` artifact (`verdict`, or `<scope>/verdict` in a
/// sub-orchestration).
pub fn verdict_artifact(artifacts: &[ApiArtifact]) -> Option<String> {
    artifacts
        .iter()
        .rev()
        .find(|a| a.name == "verdict" || a.name.ends_with("/verdict"))
        .map(|a| a.name.clone())
}

fn allow_decision(scope: PermissionScope) -> &'static str {
    match scope {
        PermissionScope::Once => "allow_once",
        PermissionScope::Project => "allow_always_project",
        PermissionScope::Agent => "allow_always_agent",
    }
}

/// JSON body of `POST /inbox/{request}/answer`. `None` for [`Answer::PauseTask`]: nothing is
/// answered, the execution is paused instead (the request waits).
pub fn answer_body(answer: &AnswerRequest) -> Option<Value> {
    let comment = answer.comment.clone().filter(|c| !c.trim().is_empty());
    let words = &answer.words;
    Some(match &answer.answer {
        Answer::Allow(scope) => json!({ "decision": allow_decision(*scope) }),
        Answer::AllowFolder(scope, folder) => {
            json!({ "decision": allow_decision(*scope), "folder": folder })
        }
        Answer::Deny => json!({ "decision": "deny" }),
        Answer::Reply(text) => words.join(json!({ "kind": "reply", "text": text })),
        Answer::Approve => words.join(json!({ "kind": "approve", "comment": comment })),
        Answer::RequestChanges => {
            words.join(json!({ "kind": "reject", "feedback": comment.unwrap_or_default() }))
        }
        Answer::Retry => json!({ "kind": "retry" }),
        Answer::Skip => json!({ "kind": "skip" }),
        Answer::Abort => json!({ "kind": "abort" }),
        // Pausing and answering a proposal do not go through this route.
        Answer::PauseTask | Answer::AcceptProposal(_) | Answer::DismissProposal => return None,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_decision_names_the_reports_nobody_wrote() {
        let item = |missing: serde_json::Value| -> ApiInboxItem {
            serde_json::from_value(json!({
                "request": "r1", "step": "gate", "kind": "review", "prompt": "Read this", "seq": 3,
                "requested_at": "2026-12-01T10:00:00Z", "execution": "e1", "project": "demo",
                "task": "t1", "missing": missing
            }))
            .unwrap()
        };
        let now: Timestamp = "2026-12-01T10:05:00Z".parse().unwrap();
        let told = format!("{:?}", decision(&item(json!(["summary.md"])), now).body);
        assert!(told.contains("Read this"), "{told}");
        assert_eq!(told.matches("summary.md").count(), 1, "{told}");
        let silent = format!("{:?}", decision(&item(json!([])), now).body);
        assert!(!silent.contains("summary.md"), "{silent}");
    }

    #[test]
    fn an_agent_that_goes_in_circles_brings_its_tries() {
        let read = |details: serde_json::Value| {
            let alert: ApiAlert = serde_json::from_value(json!({
                "id": "a1", "rule": "goes_in_circles", "execution": "e1", "project": "demo",
                "task": "t1", "agent": "dev", "since": "2026-12-01T10:00:00Z", "details": details
            }))
            .unwrap();
            let now: Timestamp = "2026-12-01T10:05:00Z".parse().unwrap();
            match alert_decision(&alert, now).unwrap().body {
                DecisionBody::StuckAlert { rule, details, .. } => {
                    assert_eq!(rule, StallRule::GoesInCircles);
                    details
                }
                other => panic!("{other:?}"),
            }
        };
        let details = read(json!({
            "count": 4, "cause": "same_check", "subject": "reads a ticket",
            "attempts": [
                {"at": "2026-12-01T09:50:00Z", "text": "expected a title"},
                {"at": "2026-12-01T09:58:00Z", "text": "expected a title", "files": ["a.rs"]}
            ]
        }));
        assert_eq!(details.cause, Some(CirclesCause::SameCheck));
        assert_eq!(details.subject.as_deref(), Some("reads a ticket"));
        assert_eq!(details.attempts.len(), 2);
        assert_eq!(details.attempts[1].files, ["a.rs"]);
        // A cause of a newer service: the alert stays, without it.
        let newer = read(json!({ "count": 3, "cause": "from_the_future" }));
        assert_eq!((newer.cause, newer.count), (None, Some(3)));
    }
}
