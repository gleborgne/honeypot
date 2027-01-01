//! What a task did and what it asks: the text at its top, the questions of its documents, its
//! logbook of batches and the result of a run. Every sentence comes written from
//! `honeypot_view`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{DocumentLink, MoodView};

/// The mark before a fact. Its words say everything already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FactKind {
    Files,
    TestsPassed,
    TestsFailed,
    Document,
    Points,
    Plain,
}

/// "4 files in this batch", and what it opens on the phone.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct FactView {
    pub kind: FactKind,
    pub text: String,
    /// Opens the changes of the last run.
    pub changes: bool,
    pub document: Option<DocumentPlace>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DocumentPlace {
    pub name: String,
    /// `None`: the newest one.
    pub version: Option<u32>,
}

/// The text at the top of a task: "Where it stands", or "What was done" once it is over.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct StandingView {
    pub title: String,
    pub when: Option<String>,
    pub text: String,
    /// `text` is then the Markdown of this document; its title is the words of the link.
    pub document: Option<DocumentLink>,
    pub author: Option<String>,
    pub facts: Vec<FactView>,
    /// The last note, once the work went further: "Before, at 18:43: …".
    pub before: Option<String>,
}

/// A question written in a document. The same one asked in the conversation is this card too.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct QuestionView {
    pub document: String,
    pub id: String,
    /// Of the text on this card, sent back with the answer.
    pub mark: Option<String>,
    /// "Your turn", or "To decide" when the work goes on.
    pub title: String,
    pub detail: String,
    pub mood: MoodView,
    pub text: String,
    pub why: Option<String>,
    /// Who asks it, and where.
    pub asked: String,
    pub choices: Vec<QuestionChoice>,
    pub answered: Option<AnsweredView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct QuestionChoice {
    pub id: String,
    pub label: String,
    /// "recommended": this one has the dark button.
    pub recommended: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AnsweredView {
    pub text: String,
    /// "Said at 17:40. Dev read it."
    pub note: Option<String>,
    /// "Change the answer"; `None` once an agent read it.
    pub change: Option<String>,
    /// No agent has it: it leaves with the next answers sent.
    pub kept: bool,
}

/// `POST …/documents/{name}/questions/{question}/answer`: one of the two, never both.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct QuestionAnswerBody {
    /// The id of a choice.
    #[ts(optional)]
    pub option: Option<String>,
    #[ts(optional)]
    pub text: Option<String>,
    /// `QuestionView::mark`: the question the human read.
    #[ts(optional)]
    pub mark: Option<String>,
}

/// One answer of [`AnswersBody`].
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct GivenAnswerBody {
    pub document: String,
    pub question: String,
    /// The id of a choice. One of the two, never both.
    #[ts(optional)]
    pub option: Option<String>,
    #[ts(optional)]
    pub text: Option<String>,
    /// `QuestionView::mark`: the question the human read.
    #[ts(optional)]
    pub mark: Option<String>,
}

/// `POST /api/tasks/{id}/answers`: they leave in one message, with the answers still kept.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct AnswersBody {
    /// Empty: only those still kept.
    pub answers: Vec<GivenAnswerBody>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct LogbookPage {
    /// The batch at work now.
    pub current: Option<CurrentBatchView>,
    /// The newest first.
    pub batches: Vec<BatchView>,
    /// The older ones are on the PC.
    pub more: Option<String>,
    /// Why no note is written.
    pub unavailable: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct CurrentBatchView {
    pub text: String,
    pub asked: Option<String>,
    /// Somebody works: a dot may beat.
    pub turns: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct BatchView {
    /// For the routes that change it.
    pub id: String,
    pub number: u32,
    pub title: String,
    pub when: String,
    /// "42 min".
    pub took: String,
    /// "Interrupted by a restart".
    pub stopped: Option<String>,
    /// Its last line, when it is folded.
    pub folded: Option<String>,
    pub open: bool,
    pub rows: Vec<BatchRowView>,
    pub author: String,
    pub facts: Vec<FactView>,
    /// "The note is being written".
    pub writing: Option<String>,
    /// "Correct this card", or "Write this card" when nobody did.
    pub write: String,
    pub redo: Option<RedoView>,
}

/// Has the concierge write the card again.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RedoView {
    pub title: String,
    /// The human wrote this one: asked before it is lost.
    pub erases: Option<ErasesView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ErasesView {
    pub text: String,
    pub redo: String,
    pub keep: String,
}

/// `GET /api/tasks/{id}/logbook/{batch}`: the card as it is corrected, one line of a field being
/// one line of the card.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct NoteDraftView {
    pub done: NoteFieldView,
    pub left: NoteFieldView,
    /// Only the newest batch says where the task stands.
    pub now: Option<NoteFieldView>,
    /// The questions: shown, never edited.
    pub decide: Option<KeptQuestionsView>,
    pub save: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct NoteFieldView {
    pub label: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct KeptQuestionsView {
    pub label: String,
    pub questions: Vec<KeptQuestionView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct KeptQuestionView {
    pub text: String,
    /// "Question of Dev: its text does not change".
    pub why: String,
}

/// `POST /api/tasks/{id}/logbook/{batch}`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct NoteBody {
    pub done: String,
    pub left: String,
    /// `None`: it was not on the screen.
    pub now: Option<String>,
}

/// `POST /api/tasks/{id}/logbook/{batch}/redo`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct RedoBody {
    /// The human said yes to [`ErasesView`].
    pub erase: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct BatchRowView {
    /// "Done", "Left", "To decide"…
    pub label: String,
    pub lines: Vec<BatchLineView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct BatchLineView {
    pub text: String,
    /// What the human answered.
    pub answer: Option<String>,
    pub when: Option<String>,
}

/// What a run gave: before a review, and on the page of a task that stopped.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReportView {
    pub title: String,
    pub text: Option<String>,
    pub author: Option<String>,
    pub facts: Vec<FactView>,
    pub failed: bool,
    /// What can still be done after a failure, how fresh the code is, what is left to decide or
    /// was written and not published: one sentence each.
    pub notes: Vec<String>,
    pub document: Option<DocumentPlace>,
}

/// `POST /api/story`: what happened since the last visit, told by the concierge.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct StoryView {
    /// Markdown; its links open the tasks on the phone.
    pub text: String,
    pub author: Option<String>,
    /// "Write it again".
    pub again: Option<String>,
    pub close: String,
}
