//! What a guided review sends: the message being written, the approval with what becomes of the
//! open points, the corrections. What is said of one request goes by the routes of the points.

use std::collections::BTreeMap;

use honeypot_client::points::DraftSaved;
use honeypot_client::{ClientError, Decided, DecisionBody};
use honeypot_core::{OpenChoice, RequestId, ReviewDraft};
use honeypot_i18n::tr;
use honeypot_view::review::{self as model, After, Answering, Review, Writing};

use super::request::{self, choices};
use super::review::{Read, refused, revision};
use crate::caller::Pc;
use crate::dto::*;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// Keeps the message in the draft of the review, shared with the PC. The comments on the code
/// are written there on the PC: they stay.
pub(crate) fn draft(pc: &Pc<'_>, id: &RequestId, body: GuidedDraftBody) -> Answer<GuidedSaved> {
    let decision = request::find(pc, id)?;
    if !matches!(decision.body, DecisionBody::DiffReview { .. }) {
        return Err(Refusal::not_found());
    }
    let kept = pc.review_draft(&decision.task)?;
    let draft = ReviewDraft {
        revision: body.revision.into(),
        at: None,
        request: Some(id.clone()),
        message: body.message.clone(),
        comments: kept.comments,
    };
    Ok(match pc.save_review_draft(&decision.task, &draft)? {
        DraftSaved::Saved(saved) => GuidedSaved {
            revision: revision(saved.revision),
            conflict: None,
        },
        DraftSaved::Changed(there) => {
            // An empty message is one too: clearing what another device wrote is asked first.
            let other = there.message != body.message;
            GuidedSaved {
                revision: revision(there.revision),
                conflict: other.then(|| GuidedConflict {
                    text: tr("ui.guided.conflict"),
                    take: tr("ui.guided.conflict.take"),
                    keep: tr("ui.guided.conflict.keep"),
                    message: there.message,
                }),
            }
        }
    })
}

/// What was on the screen of the phone: an answer is about that, never about what is read now.
struct Shown {
    seen: Option<String>,
    documents: BTreeMap<String, u32>,
    draft: u32,
}

/// What both answers check, and what they are made from.
struct Given {
    read: Read,
    writing: Writing,
    shown: Shown,
}

impl Given {
    fn of(
        pc: &Pc<'_>,
        id: &RequestId,
        kind: AnswerKind,
        message: String,
        shown: Shown,
    ) -> Answer<Self> {
        let read = Read::of(pc, id)?;
        if let Some(why) = read.code.forbids(kind) {
            return Err(Refusal::conflict(why));
        }
        let mut writing = read.writing();
        writing.message = message;
        Ok(Self {
            read,
            writing,
            shown,
        })
    }

    /// The phone was given a revision: an answer without it is one to nobody knows what.
    fn moved(&self) -> Option<ClientError> {
        let now = self.read.code.revision()?;
        (self.shown.seen.as_ref() != Some(&now)).then(|| ClientError::Api {
            code: "code_changed".into(),
            message: String::new(),
        })
    }

    /// What the human has to say yes to first.
    fn confirmed(&self, pc: &Pc<'_>, kind: AnswerKind, confirmed: bool) -> Answer<()> {
        let choices = choices(pc, &self.read.decision, &self.read.code);
        // A team is offered since: the plan is answered on its page.
        let choice = (choices.iter().find(|choice| choice.kind == kind))
            .ok_or_else(|| Refusal::conflict("state_changed"))?;
        match choice.confirm.is_some() && !confirmed {
            true => Err(Refusal::conflict("confirmation_required")),
            false => Ok(()),
        }
    }

    /// The answer as the screen had it: the service refuses what moved since.
    fn decision(
        &self,
        review: &Review<'_>,
        open: Option<OpenChoice>,
    ) -> honeypot_client::ReviewDecision {
        let mut decision = review.decision(open);
        decision.words.seen.clone_from(&self.shown.seen);
        decision.documents.clone_from(&self.shown.documents);
        // Points that leave alone name no draft: it stays.
        decision.draft = decision.draft.map(|_| self.shown.draft.into());
        decision
    }

    /// A refusal of the service, with its ways out; else the error it is.
    fn refusal(
        &mut self,
        pc: &Pc<'_>,
        asked: Answering,
        error: ClientError,
    ) -> Answer<GuidedAnswer> {
        let id = self.read.decision.id.clone();
        match &error {
            ClientError::NotFound(_) => return Err(request::taken(pc, &id, error)),
            ClientError::Api { code, .. }
                if matches!(code.as_str(), "unknown_request" | "already_answered") =>
            {
                return Err(request::taken(pc, &id, error));
            }
            ClientError::Api { code, .. } if code == "approval_message_unsent" => {
                return Err(error.into());
            }
            ClientError::Api { code, .. } if code != "internal" && code != "not_paired" => {}
            _ => return Err(error.into()),
        }
        self.writing.refused(&error);
        let review = self.read.review(&self.writing, pc.now);
        Ok(GuidedAnswer {
            done: None,
            refused: Some(refused(&review, asked, &error)),
        })
    }
}

fn done(after: After, goes_on: Option<PointLinkView>) -> GuidedAnswer {
    let opens = after.opens.map(|(label, task)| PointLinkView {
        id: task.to_string(),
        label,
    });
    GuidedAnswer {
        done: Some(GuidedDone {
            text: without_folders(&after.text),
            task: opens.or(goes_on),
        }),
        refused: None,
    }
}

/// "Open the task", for work that goes on.
fn back_to(read: &Read) -> PointLinkView {
    PointLinkView {
        id: read.decision.task.to_string(),
        label: tr("ui.points.task.open"),
    }
}

pub(crate) fn approve(
    pc: &Pc<'_>,
    id: &RequestId,
    body: GuidedApproveBody,
) -> Answer<GuidedAnswer> {
    let mut given = Given::of(
        pc,
        id,
        AnswerKind::Approve,
        body.message,
        Shown {
            seen: body.seen,
            documents: body.documents,
            draft: body.revision,
        },
    )?;
    if let Some(error) = given.moved() {
        return given.refusal(pc, Answering::Approve, error);
    }
    let open = body.open.map(|choice| match choice {
        GuidedChoice::SendBack => OpenChoice::SendBack,
        GuidedChoice::NewTask => OpenChoice::NewTask,
        GuidedChoice::Accept => OpenChoice::Accept,
        GuidedChoice::MarkDone => OpenChoice::MarkDone,
    });
    // Points settled on the PC meanwhile: sending them back would approve the review instead.
    let nothing_open =
        model::open_points_panel(&given.read.review(&given.writing, pc.now)).is_none();
    if nothing_open
        && matches!(
            open,
            Some(OpenChoice::SendBack | OpenChoice::NewTask | OpenChoice::MarkDone)
        )
    {
        let error = ClientError::Api {
            code: "nothing_open".into(),
            message: String::new(),
        };
        return given.refusal(pc, Answering::Approve, error);
    }
    // Sending points back is asking for changes.
    let kind = match open {
        Some(OpenChoice::SendBack) => AnswerKind::RequestChanges,
        _ => AnswerKind::Approve,
    };
    given.confirmed(pc, kind, body.confirmed)?;
    let review = given.read.review(&given.writing, pc.now);
    let decision = given.decision(&review, open);
    let answered: Result<Decided, _> = pc.approve_review_from(&pc.device, id, &decision);
    match answered {
        Ok(decided) => {
            let after = model::after_approval(&review, &decided);
            let goes_on = after.goes_on.then(|| back_to(&given.read));
            Ok(done(after, goes_on))
        }
        Err(error) => given.refusal(pc, Answering::Approve, error),
    }
}

pub(crate) fn corrections(
    pc: &Pc<'_>,
    id: &RequestId,
    body: GuidedCorrectionsBody,
) -> Answer<GuidedAnswer> {
    let mut given = Given::of(
        pc,
        id,
        AnswerKind::RequestChanges,
        body.message,
        Shown {
            seen: body.seen,
            documents: body.documents,
            draft: body.revision,
        },
    )?;
    if let Some(error) = given.moved() {
        return given.refusal(pc, Answering::Corrections, error);
    }
    given.confirmed(pc, AnswerKind::RequestChanges, body.confirmed)?;
    let review = given.read.review(&given.writing, pc.now);
    let decision = given.decision(&review, None);
    let task = &given.read.decision.task;
    match pc.ask_corrections_from(&pc.device, task, id, None, &decision) {
        Ok(()) => {
            let after = model::after_corrections(&review);
            Ok(done(after, Some(back_to(&given.read))))
        }
        Err(error) => given.refusal(pc, Answering::Corrections, error),
    }
}
