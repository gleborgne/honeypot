//! One request of an agent, and the answer of the human. The answer is checked against what the
//! server offers at that moment, never against what the phone says it showed.

use axum::http::StatusCode;
use honeypot_client::{
    Answer as Reply, AnswerRequest, ClientError, Decision, DecisionBody, PermissionScope,
    ReviewView, ReviewWords, VerdictKind,
};
use honeypot_core::RequestId;
use honeypot_core::answered::{AnsweredBy, AnsweredOutcome, AnsweredRequest};
use honeypot_i18n::{tr, trf};
use honeypot_view::viewmodel::{quick_review, relative_when};
use jiff::Timestamp;

use super::{accept, board, effects, labelled, permission, task};
use crate::caller::Pc;
use crate::dto::{
    AnswerBody, AnswerKind, Choice, Confirm, PlanPart, QuestionPart, RequestView, ReviewPart,
};
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

pub(crate) fn view(pc: &Pc<'_>, id: &RequestId) -> Answer<RequestView> {
    let decision = find(pc, id)?;
    let row = board::row_of(pc, &decision.task)?;
    let card =
        board::card(&decision, row.as_ref(), pc.now).ok_or_else(|| unknown_or_answered(pc, id))?;
    let asked = permission::of(&decision, workdir(pc, &decision).as_deref());
    let mut view = RequestView {
        card,
        text: String::new(),
        permission: None,
        question: None,
        review: None,
        plan: None,
        choices: choices(pc, &decision),
    };
    match &decision.body {
        DecisionBody::Permission { agent, reason, .. } => {
            view.text = reason.clone();
            view.permission = asked.map(|asked| asked.part(agent));
        }
        DecisionBody::Question { text, options } => {
            // A gate of the recipe names its documents with their folders.
            view.text = without_folders(text);
            view.question = Some(QuestionPart {
                options: options.clone(),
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
        DecisionBody::DiffReview { summary, .. } => {
            view.review = Some(review(pc, &decision, summary)?);
        }
        DecisionBody::StepFailure { error, .. } => view.text = without_folders(error),
        DecisionBody::TaskProposal { .. } | DecisionBody::StuckAlert { .. } => {}
    }
    Ok(view)
}

pub(crate) fn answer(pc: &Pc<'_>, id: &RequestId, body: AnswerBody) -> Answer<()> {
    let decision = find(pc, id)?;
    let words = accept(&choices(pc, &decision), &body)?;
    let said = || (!words.is_empty()).then(|| words.clone());
    let is_review = matches!(decision.body, DecisionBody::DiffReview { .. });
    if is_review && body.kind == AnswerKind::Approve && body.seen.is_none() {
        // The phone was given a revision: an approval without it is one of nobody knows what.
        let code = pc.review_code(&decision.execution)?;
        if code.revision.is_some() {
            return Err(Refusal::conflict("code_changed"));
        }
    }
    let review_words = ReviewWords {
        seen: body.seen.filter(|_| is_review),
        message: said().filter(|_| is_review),
        comments: Vec::new(),
    };
    let request = match body.kind {
        AnswerKind::Allow => Reply::Allow(PermissionScope::Once).into(),
        AnswerKind::Deny => Reply::Deny.into(),
        AnswerKind::Reply => Reply::Reply(words.clone()).into(),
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
    pc.answer_from(&pc.device, id, request)
        .map_err(|error| taken(pc, id, error))
}

/// The request, while it waits.
fn find(pc: &Pc<'_>, id: &RequestId) -> Answer<Decision> {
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
    let gone = match &error {
        ClientError::NotFound(_) => true,
        ClientError::Api { code, .. } => {
            matches!(code.as_str(), "unknown_request" | "already_answered")
        }
        _ => false,
    };
    if gone {
        unknown_or_answered(pc, id)
    } else {
        error.into()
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

/// The buttons of a request, main one last.
fn choices(pc: &Pc<'_>, decision: &Decision) -> Vec<Choice> {
    let choice = |kind, key: &str, needs_text, confirm: Option<Confirm>| Choice {
        kind,
        label: tr(key),
        primary: false,
        needs_text,
        confirm,
    };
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
                if effects.reject_ends {
                    Some(effects::confirm_end("mobile_gateway.confirm.end"))
                } else {
                    effects::confirm(&effects.rejected, "mobile_gateway.confirm.changes")
                },
            );
            // Like on the PC, the main button follows the advice of the reviewer.
            if blocked {
                vec![approve, changes]
            } else {
                vec![changes, approve]
            }
        }
        DecisionBody::StepFailure { .. } => {
            let effects = effects::of(pc, decision);
            // Skipping goes on with what follows, trying again does the step and goes on too.
            let again = [effects.again, effects.next.clone()].concat();
            vec![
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
    let run = pc.execution(&decision.task).ok().flatten()?;
    let same = run.id == decision.execution;
    run.workdirs.into_iter().next().filter(|_| same)
}

fn review(pc: &Pc<'_>, decision: &Decision, summary: &str) -> Answer<ReviewPart> {
    // The review of the task is the one of its last run: this one may be of another.
    let whole: Option<ReviewView> =
        Some(pc.review(&decision.task)?).filter(|review| review.execution == decision.execution);
    let verdict = match &decision.body {
        DecisionBody::DiffReview { verdict, .. } => verdict.clone(),
        _ => None,
    }
    .or_else(|| whole.as_ref().and_then(|review| review.verdict.clone()));
    let approved = (verdict.as_ref()).is_some_and(|verdict| verdict.kind == VerdictKind::Approved);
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
    let (seen, files) = match &whole {
        Some(review) => (review.code.revision.clone(), review.diff.files.clone()),
        None => {
            // The revision first: a change made in between is refused rather than missed.
            let seen = pc.review_code(&decision.execution)?.revision;
            (seen, pc.diff(&decision.execution)?.files)
        }
    };
    let text = (whole.as_ref())
        .map(|review| review.summary_md.trim())
        .filter(|text| !text.is_empty())
        .unwrap_or(summary.trim());
    let criteria = whole.iter().flat_map(|review| &review.criteria);
    Ok(ReviewPart {
        verdict: said,
        approved,
        // Without a summary of the agents, it is the sentence of the gate, with its folders.
        summary: without_folders(text),
        criteria: criteria
            .map(|criterion| task::criterion(&criterion.text, &criterion.proof))
            .collect(),
        files: files.len() as u32,
        added: files.iter().map(|file| file.added).sum(),
        removed: files.iter().map(|file| file.removed).sum(),
        seen,
        next: effects::sentence(&effects::of(pc, decision).next),
    })
}
