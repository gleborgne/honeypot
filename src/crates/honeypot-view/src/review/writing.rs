//! What the human is doing in a review, the same object for the PC and the phone.
//!
//! The message and the comments are saved in the draft of the review, shared by the devices. What
//! is said of a request is saved on the point at once (`judge_point`), so it is shared too. The
//! rest stays on this device: a note half typed, the files opened, what is unfolded.

use std::collections::{BTreeMap, BTreeSet};

use honeypot_client::ClientError;
use honeypot_client::points::{DraftSaved, Judgement};
use honeypot_core::projection::PointView;
use honeypot_core::review_guide::{RequestState, ReviewGuide};
use honeypot_core::{FileClass, OpenChoice, RequestId, ReviewDraft};
use honeypot_i18n::{tr, trf};

use crate::board::{full_stop, upper_first};
use crate::points;
use crate::review_comments::ReviewComments;

/// What the right side shows; what one screen of the phone shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Selected {
    /// The id of its point.
    Request(u64),
    Code(FileClass),
}

/// What is open over the buttons of the bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Corrections,
    OpenPoints {
        /// "Approve and close" was asked: once approved, the task is closed too.
        closes: bool,
    },
}

impl Panel {
    /// The choice made here closes the task, unless it sends the points back.
    pub fn closes(self) -> bool {
        self == Panel::OpenPoints { closes: true }
    }
}

/// A file as it was when it was opened: changed again, it is not seen any more.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileKey {
    pub repo: String,
    pub path: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Judged {
    state: RequestState,
    /// For "do again": what to show again if the service refuses it.
    note: String,
    /// The service did not answer yet.
    sending: bool,
    /// The guide was asked for after that answer: it says the same.
    in_guide: bool,
}

/// Another device wrote in the same draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// "Your review changed on another device."
    pub text: String,
    /// "Take the other version": [`Writing::take_other`].
    pub take: String,
    /// "Keep this one": [`Writing::keep_mine`].
    pub keep: String,
}

/// The service did not keep what was written here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotSaved {
    /// "Your review is not saved. ..."
    pub text: String,
    /// "Try again": [`Writing::save_again`].
    pub again: String,
}

/// A draft that could not be saved: it is not sent again as it is, all by itself.
#[derive(Debug, Clone, PartialEq)]
struct Refused {
    draft: ReviewDraft,
    error: ClientError,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Writing {
    request: Option<RequestId>,
    pub message: String,
    pub comments: ReviewComments,
    /// What the service holds, as far as this device knows.
    kept: ReviewDraft,
    /// What another device wrote, while this one was writing too.
    other: Option<ReviewDraft>,
    /// The service refused an answer because of the draft: the human chooses, even when nothing
    /// was written here since the last save.
    disputed: bool,
    refused: Option<Refused>,
    pub selected: Option<Selected>,
    /// The requests that did not change since they were found good are shown.
    pub unfolded: bool,
    /// The whole code of the task, in place of the one of the request.
    pub whole: bool,
    pub panel: Option<Panel>,
    /// The notes of "do again" being typed, by point.
    notes: BTreeMap<u64, String>,
    judged: BTreeMap<u64, Judged>,
    seen: BTreeSet<FileKey>,
    /// Asking for corrections would stop the work here: the service said so.
    stops: bool,
}

impl Writing {
    /// A review that opens. Its message is not thrown away when it was written for an earlier
    /// review: it was never sent.
    pub fn open(guide: &ReviewGuide, draft: ReviewDraft) -> Self {
        let mut writing = Self {
            request: guide.request.clone(),
            message: draft.message.clone(),
            comments: ReviewComments::from_notes(&draft.comments),
            kept: draft,
            ..Self::default()
        };
        writing.selected = super::moving::first(guide, |request| request.state);
        writing
    }

    /// The guide is asked for now. Call it before each read: one that was on its way when the
    /// human said something of a request does not know it, and would take it back on the screen.
    pub fn asks(&mut self) {
        for judged in self.judged.values_mut() {
            judged.in_guide = !judged.sending;
        }
    }

    /// The guide was read again: what it says replaces what was only known here when it was
    /// asked for ([`Writing::asks`]). Another review starts from nothing, the draft put aside.
    pub fn settle(&mut self, guide: &ReviewGuide) {
        self.judged.retain(|_, judged| !judged.in_guide);
        if self.request != guide.request {
            self.request.clone_from(&guide.request);
            self.judged.clear();
            self.panel = None;
            self.whole = false;
            self.stops = false;
            self.selected = None;
        }
        let requests = &guide.requests;
        let there = |id: u64| requests.iter().any(|r| r.point == id);
        self.notes.retain(|id, _| there(*id));
        let gone = match self.selected {
            Some(Selected::Request(id)) => !there(id),
            Some(Selected::Code(class)) => super::column::files_of(guide, class).is_empty(),
            None => true,
        };
        if gone {
            self.selected = super::moving::first(guide, |request| request.state);
        }
    }

    pub fn select(&mut self, selected: Selected) {
        self.selected = Some(selected);
        self.whole = false;
    }

    // ---------------------------------------------------------- the draft of the service

    fn mine(&self, draft: &ReviewDraft) -> bool {
        draft.message == self.message && draft.comments == self.comments.notes()
    }

    /// What to give to `save_review_draft`; `None` when nothing changed since the last time,
    /// when the last try failed on the same words, or while the human has not chosen between two
    /// versions.
    pub fn to_save(&self) -> Option<ReviewDraft> {
        let failed = |refused: &Refused| self.mine(&refused.draft);
        if self.other.is_some() || self.is_saved() || self.refused.as_ref().is_some_and(failed) {
            return None;
        }
        Some(ReviewDraft {
            revision: self.kept.revision,
            at: None,
            request: self.request.clone(),
            message: self.message.clone(),
            comments: self.comments.notes(),
        })
    }

    /// The service holds what is written here.
    pub fn is_saved(&self) -> bool {
        self.mine(&self.kept)
    }

    /// `save_review_draft` failed on this draft. It is tried again when it changes, when the
    /// human asks for it, or, if the service only could not be reached, at the next read.
    pub fn not_saved(&mut self, draft: ReviewDraft, error: ClientError) {
        self.refused = Some(Refused { draft, error });
    }

    pub fn save_again(&mut self) {
        self.refused = None;
    }

    /// What to say while the words on the screen could not be saved.
    pub fn failure(&self) -> Option<NotSaved> {
        let refused = self.refused.as_ref();
        let refused = refused.filter(|r| self.mine(&r.draft) && !self.is_saved())?;
        let why = full_stop(&upper_first(&refused.error.to_string()));
        Some(NotSaved {
            text: trf("ui.guided.not_saved", &[("why", why)]),
            again: tr("ui.guided.not_saved.again"),
        })
    }

    /// The human left something here that the service does not have.
    pub fn is_unfinished(&self) -> bool {
        !self.is_saved() || self.other.is_some() || !self.notes.is_empty() || self.is_judging()
    }

    /// Whether anything was done here: a review only looked at is forgotten when the human goes
    /// elsewhere.
    pub fn is_begun(&self) -> bool {
        let words = !self.message.is_empty() || !self.comments.is_empty();
        words || !self.seen.is_empty() || self.is_unfinished()
    }

    /// The answer of `save_review_draft`. What was typed meanwhile is still to save.
    pub fn saved(&mut self, saved: DraftSaved) {
        self.refused = None;
        match saved {
            DraftSaved::Saved(draft) => self.kept = draft,
            // What the service holds is right, whatever its revision.
            DraftSaved::Changed(draft) => self.compare(draft),
        }
    }

    /// The draft was read again. What another device wrote is taken when nothing was written
    /// here since the last save; else the human chooses ([`Writing::conflict`]).
    pub fn read(&mut self, draft: ReviewDraft) {
        if self.refused.as_ref().is_some_and(|r| !r.error.is_refusal()) {
            self.refused = None;
        }
        if draft.revision > self.kept.revision {
            self.compare(draft);
        }
    }

    fn compare(&mut self, draft: ReviewDraft) {
        if self.mine(&draft) {
            self.kept = draft;
            self.other = None;
            self.disputed = false;
        } else if self.mine(&self.kept) && !self.disputed {
            self.take(draft);
        } else {
            self.other = Some(draft);
        }
    }

    fn take(&mut self, draft: ReviewDraft) {
        self.message.clone_from(&draft.message);
        self.comments = ReviewComments::from_notes(&draft.comments);
        self.kept = draft;
        self.other = None;
        self.disputed = false;
    }

    pub fn conflict(&self) -> Option<Conflict> {
        self.other.as_ref().map(|_| Conflict {
            text: tr("ui.guided.conflict"),
            take: tr("ui.guided.conflict.take"),
            keep: tr("ui.guided.conflict.keep"),
        })
    }

    pub fn take_other(&mut self) {
        if let Some(draft) = self.other.take() {
            self.take(draft);
        }
    }

    /// The next save writes over the other version.
    pub fn keep_mine(&mut self) {
        if let Some(draft) = self.other.take() {
            self.kept = draft;
            self.disputed = false;
        }
    }

    /// The revision the words of an answer come from.
    pub(super) fn revision(&self) -> u64 {
        self.kept.revision
    }

    /// What was written on this device while the review was shown without its guide joins the
    /// draft. Where both have words, the human chooses ([`Writing::conflict`]).
    pub fn join(&mut self, message: &str, comments: &ReviewComments) {
        let mut both = false;
        if !message.trim().is_empty() && message != self.message {
            both |= !self.message.trim().is_empty();
            self.message = message.to_owned();
        }
        if !comments.is_empty() && *comments != self.comments {
            both |= !self.comments.is_empty();
            self.comments = comments.clone();
        }
        if both {
            self.other = Some(self.kept.clone());
        }
    }

    /// The answer is in: the service emptied the draft it came with. Where the open points left
    /// alone ([`super::keeps_draft`]), what is written is still here.
    pub fn sent(&mut self, open: Option<OpenChoice>) {
        if super::keeps_draft(open) {
            self.panel = None;
            return;
        }
        *self = Self {
            request: self.request.clone(),
            kept: ReviewDraft {
                revision: self.kept.revision + 1,
                ..ReviewDraft::default()
            },
            selected: self.selected,
            ..Self::default()
        };
    }

    // ---------------------------------------------------------- what is said of a request

    /// What the human said of a point since the guide was read.
    pub(super) fn judged(&self, point: u64) -> Option<RequestState> {
        self.judged.get(&point).map(|judged| judged.state)
    }

    /// The note given with it.
    pub(super) fn said(&self, point: u64) -> Option<&str> {
        self.judged.get(&point).map(|judged| judged.note.as_str())
    }

    fn judge(&mut self, point: u64, state: RequestState, note: String) {
        let judged = Judged {
            state,
            note,
            sending: true,
            in_guide: false,
        };
        self.judged.insert(point, judged);
        self.notes.remove(&point);
    }

    /// "It is good": what `judge_point` needs. `seen`: the revision of the code on the screen.
    pub fn good(&mut self, point: u64, seen: Option<String>) -> Judgement {
        self.judge(point, RequestState::Good, String::new());
        points::good(seen)
    }

    /// The note typed for "do again" is given: what `judge_point` needs.
    pub fn redo(&mut self, point: u64, seen: Option<String>) -> Judgement {
        let note = self.notes.remove(&point).unwrap_or_default();
        self.judge(point, RequestState::Redo, note.trim().to_owned());
        points::redo(&note, seen)
    }

    /// "Look again", or a note taken back: the caller calls `restore_point`.
    pub fn look_again(&mut self, point: u64) {
        self.judge(point, RequestState::ToCheck, String::new());
    }

    /// The service has it: the next guide says it.
    pub fn judgement_in(&mut self, point: u64) {
        if let Some(judged) = self.judged.get_mut(&point) {
            judged.sending = false;
        }
    }

    /// The service refused it: the request is as it was, and the note is back in its form.
    pub fn judgement_refused(&mut self, point: u64) {
        let judged = self.judged.remove(&point);
        if let Some(judged) = judged.filter(|judged| judged.state == RequestState::Redo) {
            self.notes.insert(point, judged.note);
        }
    }

    /// What was said of this point is on its way: nothing more is said of it before the service
    /// has it, or the two could arrive in the wrong order.
    pub fn is_sending(&self, point: u64) -> bool {
        self.judged.get(&point).is_some_and(|judged| judged.sending)
    }

    /// Something said is not in yet: a decision would not count it.
    pub fn is_judging(&self) -> bool {
        self.judged.values().any(|judged| judged.sending)
    }

    // ---------------------------------------------------------- the form of "do again"

    /// Opens the form, with the note already given.
    pub fn start_note(&mut self, point: &PointView) {
        if self.is_sending(point.id) {
            return;
        }
        let given = point.opinion().filter(|opinion| !opinion.good);
        let given = given.and_then(|opinion| opinion.note.clone());
        let said = self.said(point.id).map(str::to_owned);
        let text = said.or(given).unwrap_or_default();
        self.notes.entry(point.id).or_insert(text);
    }

    pub fn type_note(&mut self, point: u64, text: &str) {
        self.notes.insert(point, text.to_owned());
    }

    pub fn close_note(&mut self, point: u64) {
        self.notes.remove(&point);
    }

    /// `None`: the form is closed.
    pub fn note(&self, point: u64) -> Option<&str> {
        self.notes.get(&point).map(String::as_str)
    }

    /// A form is open on the screen: the bottom does not change under the hands of the human.
    pub(super) fn is_typing(&self) -> bool {
        let form = match self.selected {
            Some(Selected::Request(point)) => self.notes.contains_key(&point),
            _ => false,
        };
        form || self.panel == Some(Panel::Corrections)
    }

    // ---------------------------------------------------------- the files, the correction step

    pub fn see(&mut self, file: FileKey) {
        self.seen.insert(file);
    }

    pub fn has_seen(&self, file: &FileKey) -> bool {
        self.seen.contains(file)
    }

    pub(super) fn stops(&self) -> bool {
        self.stops
    }

    /// Call it with each refusal of a decision, before [`super::refusal`].
    pub fn refused(&mut self, error: &ClientError) {
        match super::refusals::code(error) {
            Some("review_stops") => {
                self.stops = true;
                self.panel = None;
            }
            Some("draft_changed") => self.disputed = true,
            _ => {}
        }
    }
}
