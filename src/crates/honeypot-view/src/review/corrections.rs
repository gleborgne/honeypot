//! "Request changes": the message, and everything that leaves with it. Nothing leaves that is not
//! on this panel.

use honeypot_core::projection::PointView;
use honeypot_core::review_guide::{RequestState, ReviewRequest};
use honeypot_core::{PointPlace, PointPromise};
use honeypot_i18n::{tr, trf, trn};

use super::{Review, request_name, state_word};
use crate::hand_edits::{concerned, edits_title, what_happens};
use crate::points::{numbers, ready, worded};
use crate::style::AppIcon;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrectionsPanel {
    /// "Request changes".
    pub title: String,
    /// "Message for the agents", in the empty field.
    pub placeholder: String,
    /// Nothing is to do again yet: the message is what to write first.
    pub write_first: bool,
    /// "Also leaving", over `leaving`.
    pub also: String,
    pub leaving: Vec<Leaving>,
    /// What was changed by hand, and what the corrections do of it.
    pub edits: Option<HandEdits>,
    /// "The 3 requests you did not look at stay to review next time."
    pub stays: Option<String>,
    /// "Send the changes": `ask_corrections` with no list of points and [`Review::decision`].
    pub send: String,
    pub can_send: bool,
    /// What is missing, while it cannot be sent.
    pub why: Option<String>,
    pub cancel: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeavingKind {
    /// A request to do again.
    Redo,
    /// The comments on the code.
    Comments,
    /// Passages of a document, kept for this review.
    Passages,
    /// The other points kept for this review.
    Points,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaving {
    pub kind: LeavingKind,
    pub icon: AppIcon,
    /// "Point 14, to do again", "3 comments on the code".
    pub text: String,
    /// The note of a request.
    pub note: Option<String>,
    /// The points it is about.
    pub ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandEdits {
    /// "4 files changed by hand, 1 commit".
    pub title: String,
    pub sentences: Vec<String>,
}

pub fn corrections_panel(review: &Review<'_>) -> CorrectionsPanel {
    let leaving = leaving(review);
    let to_check = review.tally().to_check;
    let worded = worded(Some(&review.writing.message)).is_some();
    let can_send = (worded || !leaving.is_empty()) && !review.writing.is_judging();
    CorrectionsPanel {
        title: tr("ui.review.request_changes"),
        placeholder: tr("ui.review.message"),
        write_first: !leaving.iter().any(|line| line.kind == LeavingKind::Redo),
        also: tr("ui.points.also"),
        edits: review.code.and_then(|code| {
            let edits = concerned(code, true);
            (!edits.is_empty()).then(|| HandEdits {
                title: edits_title(edits),
                sentences: what_happens(code, true),
            })
        }),
        stays: (to_check > 0).then(|| trn("ui.guided.stays_next", to_check)),
        send: tr("ui.review.send_changes"),
        why: (!worded && leaving.is_empty()).then(|| tr("ui.guided.nothing_to_send")),
        can_send,
        leaving,
        cancel: tr("ui.review.cancel_changes"),
    }
}

fn leaving(review: &Review<'_>) -> Vec<Leaving> {
    let requests = review.guide.requests.iter();
    let redo = requests.filter(|r| review.state(r) == RequestState::Redo);
    let mut leaving: Vec<Leaving> = redo.map(|request| to_redo(review, request)).collect();
    let comments = review.writing.comments.len();
    leaving.extend((comments > 0).then(|| Leaving {
        kind: LeavingKind::Comments,
        icon: AppIcon::Chat,
        text: trn("ui.guided.leaving.comments", comments),
        note: None,
        ids: Vec::new(),
    }));
    let kept = ready(review.task).filter(|p| p.promised == Some(PointPromise::Review));
    // One of the run that is to do again is already there.
    let kept = kept.filter(|p| !leaving.iter().any(|line| line.ids.contains(&p.id)));
    let (passages, points): (Vec<&PointView>, Vec<&PointView>) =
        kept.partition(|p| document(p).is_some());
    let mut documents: Vec<(&str, Vec<u64>)> = Vec::new();
    for point in passages {
        let Some(name) = document(point) else {
            continue;
        };
        match documents.iter_mut().find(|(known, _)| *known == name) {
            Some((_, ids)) => ids.push(point.id),
            None => documents.push((name, vec![point.id])),
        }
    }
    leaving.extend(documents.into_iter().map(|(name, ids)| Leaving {
        kind: LeavingKind::Passages,
        icon: AppIcon::FileRead,
        text: trf(
            "ui.guided.leaving.passages",
            &[
                ("n", ids.len().to_string()),
                ("title", document_title(review, name)),
            ],
        ),
        note: None,
        ids,
    }));
    leaving.extend((!points.is_empty()).then(|| Leaving {
        kind: LeavingKind::Points,
        icon: AppIcon::Points,
        text: trf(
            "ui.points.also.review",
            &[("n", points.len().to_string()), ("list", numbers(&points))],
        ),
        note: None,
        ids: points.iter().map(|p| p.id).collect(),
    }));
    leaving
}

fn to_redo(review: &Review<'_>, request: &ReviewRequest) -> Leaving {
    let id = request.point;
    let given = || {
        let opinion = review.point(id)?.opinion()?;
        opinion.note.as_deref()
    };
    let note = review.writing.said(id).or_else(given);
    Leaving {
        kind: LeavingKind::Redo,
        icon: AppIcon::Rollback,
        text: format!(
            "{}, {}",
            request_name(request),
            state_word(RequestState::Redo)
        ),
        note: worded(note).map(str::to_owned),
        ids: vec![id],
    }
}

fn document(point: &PointView) -> Option<&str> {
    match point.place.as_ref()? {
        PointPlace::Document { name, .. } => Some(name),
        _ => None,
    }
}

fn document_title(review: &Review<'_>, name: &str) -> String {
    let mut known = review.task.document_names.iter();
    let title = known.find(|d| d.name == name).map(|d| d.title.trim());
    title.filter(|t| !t.is_empty()).unwrap_or(name).to_owned()
}
