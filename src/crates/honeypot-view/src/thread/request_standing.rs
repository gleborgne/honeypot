//! Words shared by the desktop and phone cards for a user's latest request.

use honeypot_core::projection::requests::{
    AgentRequest, Evidence, EvidenceKind, RequestPlan, completed_results,
};
use honeypot_core::{AgentRef, ExecutionStatus, PlanStatus};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use super::{Page, Waits, pulse::action_text, stamp};
use crate::viewmodel::{format_span, seconds_since};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestStanding {
    pub title: String,
    pub when: String,
    pub lines: [(String, String); 4],
    pub now_detail: Option<String>,
    pub running: bool,
    pub waiting: bool,
    pub stages: Option<String>,
    pub steps: Vec<RequestStage>,
    pub team: Vec<(String, String)>,
    pub history: Option<String>,
    pub earlier: Vec<(String, String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StepLink {
    pub agent: AgentRef,
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestStage {
    pub title: String,
    pub detail: Option<String>,
    pub duration: Option<String>,
    pub status: PlanStatus,
    pub marker: String,
    pub link: Option<StepLink>,
}

/// A short task column can share the page with the conversation as soon as both fit.
pub fn request_layout(width: f32, has_request: bool) -> super::HomeLayout {
    match super::home_layout(width) {
        super::HomeLayout::One if has_request && width >= 920. => {
            super::HomeLayout::Two { side: 360. }
        }
        layout => layout,
    }
}

pub fn request_standing(page: &Page<'_>, waits: &Waits) -> Option<RequestStanding> {
    let source = page.thread.requests.as_ref()?;
    let now = page.now();
    let main = source.main.as_ref();
    let waiting = waits.title.is_some()
        || matches!(
            page.row.task.status,
            Some(ExecutionStatus::WaitingReview | ExecutionStatus::WaitingAnswer)
        );
    let reviewing = page.row.task.status == Some(ExecutionStatus::WaitingReview)
        || page.scene.inbox.iter().any(|decision| {
            decision.task == page.row.task.id
                && matches!(
                    decision.body,
                    honeypot_client::DecisionBody::DiffReview { .. }
                )
        });
    let primary_wait = waiting && !main.is_some_and(|work| work.running);
    let active = main.iter().filter(|work| work.running).count() + source.team.len();
    let finished = main.is_some_and(|work| work.plan.finished);
    let (here, detail) = if active > 1 {
        (
            trn("ui.requests.team", active),
            main.and_then(|work| step_detail(&work.plan, now)),
        )
    } else if finished && active == 0 {
        let duration =
            main.and_then(|work| work.plan.end.map(|end| span(work.plan.start.at, end.at)));
        let text = duration.map_or_else(
            || tr("ui.requests.finished"),
            |time| trf("ui.requests.finished_in", &[("time", time)]),
        );
        (text, None)
    } else if primary_wait && active == 0 {
        (
            tr("ui.requests.waiting"),
            main.and_then(|work| step_detail(&work.plan, now)),
        )
    } else {
        main.filter(|work| work.running)
            .or_else(|| source.team.first())
            .map_or_else(|| (String::new(), None), |work| activity(work, now))
    };
    let steps: Vec<_> = main
        .into_iter()
        .flat_map(|work| {
            work.plan.steps.iter().map(move |step| {
                let time = step.start.and_then(|start| {
                    let end = step.end.map(|end| end.at).or((active > 0
                        || primary_wait && step.status == PlanStatus::InProgress)
                        .then_some(now))?;
                    Some(span(start.at, end))
                });
                let (detail, marker) = match step.status {
                    PlanStatus::Completed => (step.result.clone(), "✓".into()),
                    PlanStatus::InProgress if primary_wait => {
                        (Some(tr("ui.requests.answer")), "?".into())
                    }
                    PlanStatus::InProgress if active > 0 => {
                        (Some(tr("ui.requests.in_progress")), "•".into())
                    }
                    _ => (None, step.number.to_string()),
                };
                RequestStage {
                    title: step.title.clone(),
                    detail,
                    duration: time,
                    status: step.status,
                    marker,
                    link: step.start.map(|mark| StepLink {
                        agent: work.agent.clone(),
                        seq: mark.seq,
                    }),
                }
            })
        })
        .collect();
    let earlier = source
        .earlier
        .iter()
        .map(|past| {
            let count = trn("ui.requests.step_count", past.steps);
            let detail = past.ended.map_or(count.clone(), |end| {
                trf(
                    "ui.requests.ended_at",
                    &[("steps", count), ("when", crate::board::at_words(end, now))],
                )
            });
            (past.text.clone(), detail, past.results.join(" · "))
        })
        .collect();
    let stages = (!steps.is_empty()).then(|| {
        trf(
            "ui.requests.steps",
            &[
                (
                    "done",
                    steps
                        .iter()
                        .filter(|step| step.status == PlanStatus::Completed)
                        .count()
                        .to_string(),
                ),
                ("total", steps.len().to_string()),
            ],
        )
    });
    let history = (!source.earlier.is_empty()).then(|| {
        trf(
            "ui.requests.history",
            &[("n", source.earlier.len().to_string())],
        )
    });
    let waiting_text = tr(match (waiting, reviewing) {
        (true, true) => "ui.requests.review",
        (true, false) => "ui.requests.answer_above",
        _ => "ui.requests.nothing_needed",
    });
    let results = main
        .map(|work| completed_results(&work.plan))
        .unwrap_or_default();
    let results = match main {
        // The steps below say the rest, each one with its own result.
        _ if !results.is_empty() => results.last().cloned().unwrap_or_default(),
        // No plan was announced for this request: its last words say how it ended.
        Some(work) if finished => {
            let said = work.plan.said.clone();
            said.unwrap_or_else(|| tr("ui.requests.nothing_told"))
        }
        _ => tr("ui.requests.no_result"),
    };
    let team = if active > 1 {
        main.iter()
            .copied()
            .filter(|work| work.running)
            .chain(&source.team)
            .map(|work| {
                let name = work
                    .label
                    .clone()
                    .unwrap_or_else(|| honeypot_client::board::spoken(&work.agent.agent));
                let (action, detail) = activity(work, now);
                let line = [Some(action), detail]
                    .into_iter()
                    .flatten()
                    .filter(|text| !text.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                (name, line)
            })
            .collect()
    } else {
        Vec::new()
    };
    Some(RequestStanding {
        title: tr("ui.thread.status"),
        when: stamp(source.at, now),
        lines: [
            (tr("ui.requests.request"), source.text.clone()),
            (tr("ui.requests.done"), results),
            (tr("ui.requests.now"), here),
            (tr("ui.requests.awaits"), waiting_text),
        ],
        now_detail: detail,
        running: active > 0,
        waiting,
        stages,
        steps,
        team,
        history,
        earlier,
    })
}

fn step_detail(plan: &RequestPlan, now: Timestamp) -> Option<String> {
    let number = plan.current?;
    let step = plan.steps.iter().find(|step| step.number == number)?;
    let count = match plan.total {
        Some(total) => trf(
            "ui.requests.step_of",
            &[("step", number.to_string()), ("total", total.to_string())],
        ),
        None => trf("ui.requests.step_number", &[("step", number.to_string())]),
    };
    Some(match step.start {
        Some(start) => trf(
            "ui.requests.since",
            &[("step", count), ("time", span(start.at, now))],
        ),
        None => count,
    })
}

fn activity(work: &AgentRequest, now: Timestamp) -> (String, Option<String>) {
    let plan = &work.plan;
    let quiet = work
        .quiet_since
        .filter(|since| seconds_since(*since, now) >= 300);
    let detail = step_detail(plan, now);
    let step = plan
        .steps
        .iter()
        .find(|step| Some(step.number) == plan.current);
    if quiet.is_none()
        && let Some(step) = step
    {
        return (step.title.clone(), detail);
    }
    let text = plan.action.as_ref().map(action_text).unwrap_or_default();
    let observed = plan.action.as_ref().map(|action| {
        trf(
            "ui.requests.observed",
            &[("time", span(action.started_at, now))],
        )
    });
    let silence = quiet.map(|since| {
        trf(
            "ui.requests.quiet",
            &[
                ("time", span(since, now)),
                ("actions", work.quiet_actions.to_string()),
            ],
        )
    });
    let detail = [observed, silence, detail]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    (text, (!detail.is_empty()).then_some(detail))
}

fn span(from: Timestamp, to: Timestamp) -> String {
    format_span(seconds_since(from, to))
}

pub fn evidence_words(evidence: Evidence) -> (String, String) {
    let key = match (evidence.kind, evidence.passed) {
        (EvidenceKind::File, _) => "ui.requests.file",
        (EvidenceKind::Read, _) => "ui.requests.read",
        (EvidenceKind::Command, Some(false)) => "ui.requests.command_failed",
        (EvidenceKind::Command, _) => "ui.requests.command",
        (EvidenceKind::Check, Some(true)) => "ui.requests.check_passed",
        (EvidenceKind::Check, Some(false)) => "ui.requests.check_failed",
        (EvidenceKind::Check, None) => "ui.requests.check",
        (EvidenceKind::Message, _) => "ui.requests.message",
    };
    (tr(key), evidence.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thread::{home_talk, sample::Open};
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;

    #[test]
    fn both_locales_say_where_the_action_came_from() {
        let demo = MockClient::new().with_request_stands();
        let open = Open::demo(&demo, demo.board_task(&"stands-quiet".into()).unwrap());
        let [fr, en] = open.both(|page| request_standing(page, &Waits::default()).unwrap());
        assert_eq!(fr.lines[2].0, "Maintenant");
        assert_eq!(en.lines[2].0, "Now");
        assert!(en.lines[2].1.ends_with("src/cards.tsx"));
        assert!(fr.now_detail.unwrap().contains("Vu dans ses actions"));
        assert!(en.now_detail.unwrap().contains("No update for"));
    }

    #[test]
    fn the_new_request_has_no_old_steps_and_the_wait_is_named() {
        let demo = MockClient::new().with_request_stands();
        let fresh = Open::demo(&demo, demo.board_task(&"stands-new".into()).unwrap());
        let en = fresh.both(|page| request_standing(page, &Waits::default()).unwrap())[1].clone();
        assert_eq!(en.lines[1].1, "Nothing yet for this request");
        assert!(en.steps.is_empty());
        assert!(en.history.is_some());

        let waiting = Open::demo(&demo, demo.board_task(&"stands-waiting".into()).unwrap());
        let [fr, en] = waiting.both(|page| {
            let talk = home_talk(
                crate::thread::blocks(page.thread, page.runs, page.now()),
                page.scene.inbox,
                &page.row.task.id,
            );
            let waits = crate::thread::waits(page, &talk);
            request_standing(page, &waits).unwrap()
        });
        assert!(fr.waiting);
        assert_eq!(fr.lines[2].1, "En pause");
        assert_eq!(en.lines[3].1, "Your answer, above");
    }
}
