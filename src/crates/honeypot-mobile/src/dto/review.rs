//! The guided review of a phone: the summary, one screen per request and per part of the rest of
//! the code, then the decision. Every word, order and right comes from `honeypot_view::review`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{
    Confirm, PointFormView, PointGestureKind, PointLinkView, PointPictureView, RequestCard,
};

/// `GET /api/requests/{id}/review`, for a review whose `RequestView::guided` is true.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedView {
    pub card: RequestCard,
    /// "HoneyPot, second review".
    pub subtitle: String,
    pub batch: Option<GuidedBatch>,
    /// `None`: no point in this review.
    pub requests: Option<GuidedRequests>,
    pub rest: Option<GuidedRest>,
    pub criteria: Option<GuidedCriteria>,
    /// One screen per request of the list, the folded ones too.
    pub pages: Vec<GuidedRequest>,
    /// One screen per part of the rest of the code.
    pub parts: Vec<GuidedPart>,
    /// "All the code".
    pub whole: String,
    pub foot: GuidedFoot,
    pub corrections: GuidedCorrections,
    /// The three choices, while points are still open: "Approve" shows them.
    pub open: Option<GuidedOpen>,
    /// The message of the corrections, as the draft of the review holds it.
    pub draft: GuidedDraft,
    /// The code shown here: an answer sends it back.
    pub seen: Option<String>,
    /// The version of each document of the task at that moment: an answer sends them back.
    #[ts(type = "Record<string, number>")]
    pub documents: BTreeMap<String, u32>,
    /// Why nothing can be answered for now: an agent works again on the code.
    pub held: Option<String>,
    /// Why it cannot be approved: the PC cannot read the changes.
    pub unreadable: Option<String>,
    /// Asked before approving.
    pub confirm_approve: Option<Confirm>,
    /// Asked before sending corrections, or sending points back.
    pub confirm_changes: Option<Confirm>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedBatch {
    /// "Report of batch 4".
    pub title: String,
    pub took: String,
    pub text: Vec<String>,
    pub author: String,
    /// "Left" and "To decide".
    pub rows: Vec<GuidedRows>,
    pub facts: Vec<GuidedFact>,
    pub reviewer: Option<GuidedReviewer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedRows {
    pub label: String,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedFact {
    pub text: String,
    /// `Some`: the tests, passed or not.
    pub passed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedReviewer {
    pub text: String,
    pub good: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GuidedState {
    ToCheck,
    Good,
    Redo,
    ToResume,
    Unchanged,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedRequests {
    pub title: String,
    pub count: String,
    pub rows: Vec<GuidedRow>,
    /// Those found good before, that did not change since.
    pub folded: Option<GuidedFolded>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedFolded {
    pub text: String,
    pub rows: Vec<GuidedRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedRow {
    pub point: u32,
    pub number: u32,
    pub title: String,
    pub state: GuidedState,
    pub word: String,
    /// "changed since you agreed".
    pub moved: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedRest {
    pub title: String,
    pub count: String,
    /// "Core, tests, generated".
    pub parts: String,
    pub rows: Vec<GuidedRestRow>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GuidedClass {
    Core,
    Tests,
    Generated,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedRestRow {
    pub class: GuidedClass,
    pub label: String,
    pub count: String,
    pub by_hand: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedCriteria {
    pub title: String,
    pub count: String,
    pub rows: Vec<GuidedCriterion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedCriterion {
    pub text: String,
    pub passed: Option<bool>,
    pub said: String,
    pub note: Option<String>,
    /// "Points 11 and 14", and the first one to open.
    pub points: Option<String>,
    pub open: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedRequest {
    pub point: u32,
    /// "Point 14".
    pub name: String,
    pub title: String,
    pub state: GuidedState,
    pub word: String,
    pub asked_title: String,
    /// What was said when it was sent back.
    pub sent_back: Option<GuidedSaid>,
    /// Markdown, like every `text` below.
    pub asked: Option<GuidedSaid>,
    pub place: Option<GuidedPlace>,
    pub pictures: Vec<PointPictureView>,
    pub answer_title: String,
    pub answer: Option<String>,
    pub proof_title: Option<String>,
    pub proof: Option<String>,
    /// The pictures of the answer and of its proof.
    pub shown: Vec<PointPictureView>,
    pub agent: Option<GuidedOpinion>,
    pub criteria: Vec<GuidedCriterion>,
    pub opinion: Option<GuidedSaid>,
    /// The buttons, the main one last.
    pub buttons: Vec<GuidedButton>,
    pub menu: Vec<GuidedButton>,
    /// The sheet of "do again", or of "add to it".
    pub form: Option<PointFormView>,
    /// `None`: not counted by the bar.
    pub progress: Option<GuidedProgress>,
    pub code: GuidedCode,
    /// Where "It is good" leads; `None`: back to the summary.
    pub next: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedSaid {
    pub who: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedPlace {
    pub text: String,
    /// What was selected.
    pub excerpt: Option<String>,
    /// Of code or of a terminal: drawn in a fixed width.
    pub code: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedOpinion {
    pub passed: bool,
    pub text: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedButton {
    /// `good` and `redo`, `complete`: `…/points/{point}/judge`. `recheck`: `…/act`.
    pub kind: PointGestureKind,
    pub label: String,
    pub dark: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedProgress {
    /// "request 3 of 4".
    pub text: String,
    /// From 1.
    pub at: u32,
    /// One per request of the bar: nothing is left to say of it.
    pub done: Vec<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedPart {
    pub class: GuidedClass,
    pub code: GuidedCode,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedCode {
    /// "Code changed during this point", "Core".
    pub title: String,
    pub count: Option<String>,
    pub summary: Option<String>,
    /// Said first: these changes are those of several points.
    pub mixed: Option<String>,
    /// What is lost, unsure, or changed by hand.
    pub notes: Vec<String>,
    pub files: Vec<GuidedFile>,
    /// "See the 2 files"; `None`: there is nothing to read.
    pub open: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedFile {
    /// With the repository when there are several.
    pub path: String,
    pub lines: String,
    pub by_hand: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedFoot {
    pub text: Option<String>,
    pub approve: GuidedAction,
    pub corrections: GuidedAction,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedAction {
    pub label: String,
    pub dark: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedCorrections {
    pub title: String,
    pub placeholder: String,
    /// Nothing is to do again: the message is written first.
    pub write_first: bool,
    pub also: String,
    pub leaving: Vec<GuidedLeaving>,
    pub edits: Option<GuidedEdits>,
    pub stays: Option<String>,
    pub send: String,
    /// Nothing leaves without a message: why it cannot be sent while it is empty.
    pub why_without_message: Option<String>,
    pub cancel: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GuidedLeavingKind {
    Redo,
    Comments,
    Passages,
    Points,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedLeaving {
    pub kind: GuidedLeavingKind,
    pub text: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedEdits {
    pub title: String,
    pub sentences: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GuidedChoice {
    SendBack,
    NewTask,
    Accept,
    MarkDone,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedOpen {
    pub title: String,
    pub note: Option<String>,
    pub choices: Vec<GuidedOpenLine>,
    pub back: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedOpenLine {
    pub choice: GuidedChoice,
    pub label: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedDraft {
    pub message: String,
    pub revision: u32,
}

/// `POST …/review/draft`: saves the message being written.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct GuidedDraftBody {
    pub message: String,
    /// The revision it was written on.
    pub revision: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedSaved {
    /// What the next save and the answer name.
    pub revision: u32,
    /// Another device wrote since: nothing was kept, the human chooses.
    pub conflict: Option<GuidedConflict>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedConflict {
    pub text: String,
    pub take: String,
    pub keep: String,
    /// The other version.
    pub message: String,
}

/// `POST …/review/approve`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct GuidedApproveBody {
    pub key: String,
    #[serde(default)]
    pub seen: Option<String>,
    /// The revision of the draft.
    pub revision: u32,
    #[serde(default)]
    pub message: String,
    /// What becomes of the points still open.
    #[serde(default)]
    pub open: Option<GuidedChoice>,
    /// `GuidedView::documents`, as it was on the screen.
    #[serde(default)]
    #[ts(type = "Record<string, number>")]
    pub documents: BTreeMap<String, u32>,
    #[serde(default)]
    pub confirmed: bool,
}

/// `POST …/review/corrections`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct GuidedCorrectionsBody {
    pub key: String,
    #[serde(default)]
    pub seen: Option<String>,
    pub revision: u32,
    #[serde(default)]
    pub message: String,
    /// `GuidedView::documents`, as it was on the screen.
    #[serde(default)]
    #[ts(type = "Record<string, number>")]
    pub documents: BTreeMap<String, u32>,
    #[serde(default)]
    pub confirmed: bool,
}

/// What became of an answer: one of the two.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedAnswer {
    pub done: Option<GuidedDone>,
    pub refused: Option<GuidedRefused>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedDone {
    pub text: String,
    /// The task to open next: the one that goes on, or the one that took the points.
    pub task: Option<PointLinkView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedRefused {
    pub text: String,
    /// The main one first.
    pub ways: Vec<GuidedWayButton>,
    /// The choices as they are now, for `choose`.
    pub open: Option<GuidedOpen>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GuidedWay {
    Choose,
    TakeOther,
    KeepMine,
    Look,
    SendAnyway,
    WholeCode,
    Leave,
    Write,
    Retry,
    Close,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct GuidedWayButton {
    pub way: GuidedWay,
    pub label: String,
}
