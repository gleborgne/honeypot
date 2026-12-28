//! One request of an agent, and the answer of the human. The answer is checked against what the
//! server offers at that moment, never against what the phone says it showed.

use axum::http::StatusCode;
use honeypot_client::{
    Answer as Reply, AnswerRequest, ClientError, Decision, DecisionBody, PermissionScope,
    ReviewView, ReviewWords, VerdictKind,
};
use honeypot_core::RequestId;
use honeypot_core::answered::{AnsweredBy, AnsweredOutcome, AnsweredRequest, OutwardAction};
use honeypot_i18n::{tr, trf};
use honeypot_view::team::team_ask;
use honeypot_view::viewmodel::{quick_review, relative_when};
use jiff::Timestamp;

use super::logbook::report_view;
use super::task::result_of;
use super::waiting_code::WaitingCode;
use super::{accept, board, effects, labelled, permission, review as guided, task, team};
use crate::caller::Pc;
use crate::dto::{
    AnswerBody, AnswerKind, Choice, Confirm, DiffView, FactKind, PlanPart, QuestionPart,
    ReportView, RequestView, ReviewPart,
};
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

pub(crate) fn view(pc: &Pc<'_>, id: &RequestId) -> Answer<RequestView> {
    let decision = find(pc, id)?;
    let row = board::row_of(pc, &decision.task)?;
    let card =
        board::card(pc, &decision, row.as_ref()).ok_or_else(|| unknown_or_answered(pc, id))?;
    let asked = permission::of(&decision, workdir(pc, &decision).as_deref());
    let mut code = WaitingCode::of(pc, &decision)?;
    if matches!(decision.body, DecisionBody::DiffReview { .. }) {
        code.read_diff(pc, &decision.execution)?;
    }
    let mut view = RequestView {
        card,
        text: String::new(),
        permission: None,
        question: None,
        review: None,
        guided: false,
        result: None,
        plan: None,
        hand_edits: code.hand_edits(),
        choices: choices(pc, &decision, &code),
    };
    match &decision.body {
        DecisionBody::Permission { agent, reason, .. } => {
            // The sentence of the card often is the reason: it is not said twice.
            let said = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
            let twice = said(&view.card.sentence).contains(&said(&without_folders(reason)));
            view.text = if twice { String::new() } else { reason.clone() };
            view.permission = asked.map(|asked| asked.part(agent));
        }
        DecisionBody::Question { text, options } => {
            // A gate of the recipe names its documents with their folders.
            view.text = without_folders(text);
            view.question = Some(QuestionPart {
                options: options.clone(),
                seen: code.revision(),
            });
        }
        DecisionBody::PlanReview {
            title,
            steps,
            criteria,
            ..
        } => {
            view.plan = Some(PlanPart {
                title: title.clone(),
                steps: steps.clone(),
                criteria: criteria.clone(),
            });
        }
        DecisionBody::DiffReview { .. } => {
            view.review = Some(review(pc, &decision, &code)?);
            // The guide ends with an approval, which the offer of a team takes the place of.
            view.guided = !team::is_offered(pc, &decision) && guided::has_guide(pc, &decision);
            let run = result_of(&decision.task, Some(decision.execution.clone()));
            view.result = report_view(pc, &run)?;
            // The changes under review are counted below, from git. What the agents touched on the
            // way is another number, and would contradict it.
            if let Some(report) = &mut view.result {
                report.facts.retain(|fact| fact.kind != FactKind::Files);
            }
            if view.guided {
                view.result = view.result.and_then(beside_guide);
            }
        }
        DecisionBody::StepFailure { error, .. } => view.text = without_folders(error),
        DecisionBody::TaskProposal { .. } | DecisionBody::StuckAlert { .. } => {}
    }
    Ok(view)
}

/// Beside a guided review, the report leaves out the points, which the guide shows itself, and
/// is nothing at all when it said only that.
fn beside_guide(mut report: ReportView) -> Option<ReportView> {
    report.facts.retain(|fact| fact.kind != FactKind::Points);
    let says = report.failed
        || report.text.is_some()
        || report.document.is_some()
        || !report.facts.is_empty()
        || !report.notes.is_empty();
    says.then_some(report)
}

pub(crate) fn answer(pc: &Pc<'_>, id: &RequestId, body: AnswerBody) -> Answer<()> {
    let decision = find(pc, id)?;
    let mut code = WaitingCode::of(pc, &decision)?;
    if body.kind == AnswerKind::Approve && matches!(decision.body, DecisionBody::DiffReview { .. })
    {
        code.read_diff(pc, &decision.execution)?;
    }
    if let Some(why) = code.forbids(body.kind) {
        return Err(Refusal::conflict(why));
    }
    let words = accept(&choices(pc, &decision, &code), &body)?;
    let pictures = body.images.unwrap_or_default();
    if !pictures.is_empty()
        && (!matches!(body.kind, AnswerKind::Approve | AnswerKind::RequestChanges)
            || !matches!(decision.body, DecisionBody::DiffReview { .. }))
    {
        return Err(Refusal::new(StatusCode::BAD_REQUEST, "bad_request"));
    }
    let images = crate::images::read(pictures)?;
    let said = || (!words.is_empty()).then(|| words.clone());
    let on_code = matches!(
        body.kind,
        AnswerKind::Approve | AnswerKind::RequestChanges | AnswerKind::Reply
    );
    // The phone was given a revision: an answer without it is one to nobody knows what. The
    // engine looks once more when it takes the answer.
    if on_code
        && code
            .revision()
            .is_some_and(|now| body.seen.as_ref() != Some(&now))
    {
        return Err(Refusal::conflict("code_changed"));
    }
    let is_review = body.kind != AnswerKind::Reply;
    let review_words = ReviewWords {
        seen: body.seen.filter(|_| on_code),
        message: said().filter(|_| is_review),
        comments: Vec::new(),
    };
    let request = match body.kind {
        AnswerKind::Allow => Reply::Allow(PermissionScope::Once).into(),
        AnswerKind::Deny => Reply::Deny.into(),
        AnswerKind::Reply => AnswerRequest {
            answer: Reply::Reply(words.clone()),
            comment: None,
            words: review_words,
        },
        AnswerKind::Approve => AnswerRequest {
            answer: Reply::Approve,
            comment: said(),
            words: review_words,
        },
        AnswerKind::RequestChanges => AnswerRequest {
            answer: Reply::RequestChanges,
            // What the agents read; `words` is what the next review shows.
            comment: said(),
            words: review_words,
        },
        AnswerKind::Retry => Reply::Retry.into(),
        AnswerKind::Skip => Reply::Skip.into(),
        AnswerKind::Abort => Reply::Abort.into(),
    };
    pc.answer_from(&pc.device, id, request, images)
        .map_err(|error| taken(pc, id, error))
}

/// The changes the request is about: those of its own run, with the revision they were read at.
pub(crate) fn diff(pc: &Pc<'_>, id: &RequestId) -> Answer<DiffView> {
    let decision = find(pc, id)?;
    // The revision first: a change made in between is refused rather than missed.
    let mut code = WaitingCode::of(pc, &decision)?;
    code.read_diff(pc, &decision.execution)?;
    let seen = code.revision();
    let diff = (code.diff.flatten()).ok_or_else(|| Refusal::conflict("diff_unavailable"))?;
    let mut view = task::cut_diff(diff, task::DIFF_LINES);
    view.seen = seen;
    Ok(view)
}

/// The request, while it waits.
pub(super) fn find(pc: &Pc<'_>, id: &RequestId) -> Answer<Decision> {
    let waiting = (pc.inbox()?.into_iter())
        .find(|decision| &decision.id == id && board::kind_of(decision).is_some());
    waiting.ok_or_else(|| unknown_or_answered(pc, id))
}

/// A request that no longer waits: who answered it, or 404.
pub(super) fn unknown_or_answered(pc: &Pc<'_>, id: &RequestId) -> Refusal {
    match pc.answered(id) {
        Ok(answered) => Refusal::already_answered(answered_text(&answered, pc.now)),
        Err(ClientError::NotFound(_)) => Refusal::new(StatusCode::NOT_FOUND, "unknown_request"),
        Err(error) => error.into(),
    }
}

/// The refusal of the service to an answer; someone else may have been faster.
pub(super) fn taken(pc: &Pc<'_>, id: &RequestId, error: ClientError) -> Refusal {
    if is_gone(&error) {
        unknown_or_answered(pc, id)
    } else {
        error.into()
    }
}

fn is_gone(error: &ClientError) -> bool {
    match error {
        ClientError::NotFound(_) => true,
        ClientError::Api { code, .. } => {
            matches!(code.as_str(), "unknown_request" | "already_answered")
        }
        _ => false,
    }
}

/// "Allowed on the PC, today at 10:42."
fn answered_text(answered: &AnsweredRequest, now: Timestamp) -> String {
    let outcome = tr(match answered.outcome {
        AnsweredOutcome::Allowed => "mobile_gateway.answered.allowed",
        AnsweredOutcome::Denied => "mobile_gateway.answered.denied",
        AnsweredOutcome::Approved => "mobile_gateway.answered.approved",
        AnsweredOutcome::ChangesRequested => "mobile_gateway.answered.changes",
        AnsweredOutcome::Answered => "mobile_gateway.answered.answered",
    });
    let place = match (answered.by, &answered.device) {
        (AnsweredBy::Phone, Some(device)) => {
            let name = device.name.clone();
            trf("mobile_gateway.answered.on_phone", &[("name", name)])
        }
        (AnsweredBy::Phone, None) => tr("mobile_gateway.answered.on_a_phone"),
        (AnsweredBy::Pc, _) => tr("mobile_gateway.answered.on_pc"),
        (AnsweredBy::Concierge, _) => tr("mobile_gateway.answered.by_concierge"),
        (AnsweredBy::HoneyPot, _) => tr("mobile_gateway.answered.by_honeypot"),
    };
    let when = relative_when(answered.at, now, &jiff::tz::TimeZone::system());
    trf(
        "mobile_gateway.answered.sentence",
        &[("outcome", outcome), ("place", place), ("when", when)],
    )
}

/// The options of a question short enough for two or three buttons, when one tap answers it:
/// nothing to confirm, no code to look at. Else none.
pub(super) fn short_options(pc: &Pc<'_>, decision: &Decision) -> Answer<Vec<String>> {
    const MOST: usize = 3;
    const CHARS: usize = 24;
    let DecisionBody::Question { options, .. } = &decision.body else {
        return Ok(Vec::new());
    };
    if team_ask(&decision.body).is_some() {
        return Ok(Vec::new());
    }
    let short = |option: &String| option.chars().count() <= CHARS;
    if options.is_empty() || options.len() > MOST || !options.iter().all(short) {
        return Ok(Vec::new());
    }
    let code = WaitingCode::of(pc, decision)?;
    let choices = choices(pc, decision, &code);
    let free = |choice: &Choice| choice.confirm.is_none() && choice.blocked.is_none();
    let simple = code.revision().is_none() && choices.iter().all(free);
    Ok(if simple { options.clone() } else { Vec::new() })
}

/// The buttons of a request, main one last. None for what a team asks: its own screen says what
/// each choice does.
pub(super) fn choices(pc: &Pc<'_>, decision: &Decision, code: &WaitingCode) -> Vec<Choice> {
    let choice = |kind, key: &str, needs_text, confirm: Option<Confirm>| Choice {
        kind,
        label: tr(key),
        explains: None,
        primary: false,
        needs_text,
        confirm,
        blocked: code.forbids(kind).map(WaitingCode::why),
    };
    if team_ask(&decision.body).is_some() {
        return Vec::new();
    }
    let mut choices = match &decision.body {
        DecisionBody::Permission { .. } => {
            return permission::of(decision, None).map_or_else(Vec::new, |asked| asked.choices());
        }
        DecisionBody::Question { .. } => vec![choice(
            AnswerKind::Reply,
            "mobile_gateway.choice.reply",
            true,
            // The question may be a gate of the recipe: the answer opens it.
            effects::confirm(
                &effects::of(pc, decision).next,
                "mobile_gateway.confirm.reply",
            ),
        )],
        DecisionBody::PlanReview { .. } | DecisionBody::DiffReview { .. } => {
            let verdict = match &decision.body {
                DecisionBody::DiffReview { verdict, .. } => verdict.as_ref(),
                _ => None,
            };
            let blocked = quick_review(verdict).is_blocked();
            let effects = effects::of(pc, decision);
            let approve = choice(
                AnswerKind::Approve,
                if blocked {
                    "ui.review.approve_anyway"
                } else {
                    "mobile_gateway.choice.approve"
                },
                false,
                effects::confirm(&effects.next, "mobile_gateway.confirm.approve"),
            );
            let changes = choice(
                AnswerKind::RequestChanges,
                "mobile_gateway.choice.changes",
                true,
                code.confirm_changes(if effects.reject_ends {
                    Some(effects::confirm_end_or(
                        &effects.rejected,
                        "mobile_gateway.confirm.end",
                    ))
                } else {
                    effects::confirm(&effects.rejected, "mobile_gateway.confirm.changes")
                }),
            );
            // Like on the PC, the main button follows the advice of the reviewer.
            if team::is_offered(pc, decision) {
                // Approved by the choice between a team and a single agent.
                vec![changes]
            } else if blocked {
                vec![approve, changes]
            } else {
                vec![changes, approve]
            }
        }
        DecisionBody::StepFailure { .. } => {
            let effects = effects::of(pc, decision);
            // Skipping goes on with what follows, trying again does the step and goes on too.
            let again = [effects.again, effects.next.clone()].concat();
            let explained = |choice: Choice, key: &str, actions: &[OutwardAction]| {
                let then = effects::sentence(actions).map(|then| format!(" {then}"));
                Choice {
                    explains: Some(tr(key) + &then.unwrap_or_default()),
                    ..choice
                }
            };
            let [abort, skip, retry] = [
                choice(
                    AnswerKind::Abort,
                    "ui.thread.answer.abort",
                    false,
                    Some(effects::confirm_end("mobile_gateway.confirm.end")),
                ),
                choice(
                    AnswerKind::Skip,
                    "ui.thread.answer.skip",
                    false,
                    effects::confirm(&effects.next, "mobile_gateway.confirm.skip"),
                ),
                choice(
                    AnswerKind::Retry,
                    "ui.thread.answer.retry",
                    false,
                    effects::confirm(&again, "mobile_gateway.confirm.retry"),
                ),
            ];
            vec![
                explained(abort, "mobile_gateway.explain.abort", &[]),
                explained(skip, "mobile_gateway.explain.skip", &effects.next),
                explained(retry, "mobile_gateway.explain.retry", &again),
            ]
        }
        DecisionBody::TaskProposal { .. } | DecisionBody::StuckAlert { .. } => Vec::new(),
    };
    if let Some(main) = choices.last_mut() {
        main.primary = true;
    }
    choices
}

fn workdir(pc: &Pc<'_>, decision: &Decision) -> Option<String> {
    let run = pc.run(&decision.task).ok().flatten()?;
    let same = run.id == decision.execution;
    run.workdirs.into_iter().next().filter(|_| same)
}

fn review(pc: &Pc<'_>, decision: &Decision, code: &WaitingCode) -> Answer<ReviewPart> {
    // The review of the task is the one of its last run: this one may be of another.
    let whole: Option<ReviewView> =
        Some(pc.review(&decision.task)?).filter(|review| review.execution == decision.execution);
    let verdict = match &decision.body {
        DecisionBody::DiffReview { verdict, .. } => verdict.clone(),
        _ => None,
    }
    .or_else(|| whole.as_ref().and_then(|review| review.verdict.clone()));
    let approved = (verdict.as_ref()).is_some_and(|verdict| verdict.kind == VerdictKind::Approved);
    let blocking = (verdict.iter().filter(|_| !approved))
        .flat_map(|verdict| &verdict.points)
        .map(|point| point.trim())
        .find(|point| !point.is_empty())
        .map(without_folders);
    let said = verdict.as_ref().map(|verdict| {
        let key = if approved {
            "ui.review.verdict.approved"
        } else {
            "ui.review.verdict.changes_requested"
        };
        let who = trf(key, &[("agent", verdict.agent.clone())]);
        let points: Vec<&str> = (verdict.points.iter())
            .map(|point| point.trim())
            .filter(|point| !point.is_empty())
            .collect();
        if approved || points.is_empty() {
            who
        } else {
            labelled(&who, &points.join(" · "))
        }
    });
    let files = (code.diff.iter().flatten())
        .map(|diff| diff.files.as_slice())
        .next()
        .unwrap_or_default();
    let text = whole.as_ref().map_or("", |review| review.summary_md.trim());
    let criteria = whole.iter().flat_map(|review| &review.criteria);
    Ok(ReviewPart {
        verdict: said,
        approved,
        summary: without_folders(text),
        criteria: criteria
            .map(|criterion| task::criterion(&criterion.text, &criterion.proof))
            .collect(),
        files: files.len() as u32,
        added: files.iter().map(|file| file.added).sum(),
        removed: files.iter().map(|file| file.removed).sum(),
        unreadable: code
            .is_unreadable()
            .then(|| WaitingCode::why("diff_unavailable")),
        seen: code.revision(),
        next: effects::sentence(&effects::of(pc, decision).next),
        blocking,
    })
}
