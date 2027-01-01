//! What a run produced and what the human does with it: the result, the versions of a document,
//! its questions, the reactions to a passage, the private notes, the files nobody published.
//!
//! [`ResultsClient`] is a supertrait of [`super::ServiceClient`]; its HTTP and cached
//! implementations live in `results/`, the demo one in `mock/board/results.rs`. The defaults
//! answer "not found": a service older than these routes has none of it.

pub use honeypot_api::documents::{
    AnswerState, Made, NewRemark, QuestionAnswer, ReactionKind, SendAnswers, SendRemarks,
};
use honeypot_core::projection::{ResultFacts, ResultTarget};
use honeypot_core::{
    DocumentKind, DocumentQuestion, ExecutionId, PrivateNote, Remark, StepId, TaskId,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::board::{Author, DocumentDetail};
use super::{ClientError, ClientResult};

mod cached;
mod http;

pub(super) use cached::{ResultsKey, ResultsValue, fetch};

/// The result of a task, or of one of its runs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TaskResult {
    #[serde(flatten)]
    pub facts: ResultFacts,
    /// Who wrote the document shown.
    #[serde(default)]
    pub author: Option<Author>,
    /// The version of that document the human read last.
    #[serde(default)]
    pub read_version: Option<u32>,
}

/// One version of a document, without its text.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DocumentVersion {
    pub version: u32,
    pub at: Timestamp,
    pub by: Author,
    pub kind: DocumentKind,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub execution: Option<ExecutionId>,
    #[serde(default)]
    pub step: Option<StepId>,
    /// The commit or the tree its author had before its eyes.
    #[serde(default)]
    pub code: Option<String>,
}

/// A question of a document, with the answer of the human when there is one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AskedQuestion {
    #[serde(flatten)]
    pub question: DocumentQuestion,
    /// The version that asked it first.
    pub version: u32,
    pub asked_at: Timestamp,
    /// What the human reads of it, in short. An answer that carries it never goes to another text.
    #[serde(default)]
    pub mark: Option<String>,
    #[serde(default)]
    pub answer: Option<GivenAnswer>,
    /// The human wrote to its agent since, and is no longer asked.
    #[serde(default)]
    pub talk: Option<Talk>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Talk {
    pub with: Author,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GivenAnswer {
    #[serde(default)]
    pub option: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    pub by: Author,
    pub at: Timestamp,
    pub state: AnswerState,
    /// The agent that has it, or will read it.
    #[serde(default)]
    pub to: Option<Author>,
    /// No agent read it: another answer may take its place.
    #[serde(default)]
    pub can_change: bool,
}

/// A question among those of all the documents of a task.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TaskQuestion {
    pub document: String,
    /// The title of the document.
    pub title: String,
    #[serde(flatten)]
    pub asked: AskedQuestion,
}

/// What the human answers: an option, or their own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionReply {
    Option(String),
    Text(String),
}

/// A document the human writes or edits. What is `None` stays as it was.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DocumentEdit {
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<DocumentKind>,
    /// The version edited; required when the document exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub based_on: Option<u32>,
}

/// What the human does with a passage of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reaction {
    pub kind: ReactionKind,
    pub version: u32,
    pub quote: String,
    /// Required for [`ReactionKind::Ask`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Reacted {
    pub made: Made,
    /// `false`: it already left.
    pub can_undo: bool,
    /// The number the human reads, for a point.
    #[serde(default)]
    pub number: Option<usize>,
    /// The agent that gets the question.
    #[serde(default)]
    pub to: Option<Author>,
}

/// The remarks left.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SentRemarks {
    /// The agent that gets them.
    pub to: Author,
}

/// A document made from a file nobody had published.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PublishedFile {
    pub name: String,
    pub version: u32,
}

fn older_service<T>() -> ClientResult<T> {
    Err(ClientError::NotFound("results".into()))
}

pub trait ResultsClient {
    /// `target.execution`: `None` for the run that says where the task stands.
    fn result(&self, target: &ResultTarget) -> ClientResult<TaskResult> {
        let _ = target;
        older_service()
    }

    /// One version of a document, with the tracking of today next to it.
    fn document_at(&self, task: &TaskId, name: &str, version: u32) -> ClientResult<DocumentDetail> {
        let _ = (task, name, version);
        older_service()
    }
    /// The last one first.
    fn document_versions(&self, task: &TaskId, name: &str) -> ClientResult<Vec<DocumentVersion>> {
        let _ = (task, name);
        older_service()
    }
    fn write_document(
        &self,
        task: &TaskId,
        name: &str,
        edit: &DocumentEdit,
    ) -> ClientResult<DocumentDetail> {
        let _ = (task, name, edit);
        older_service()
    }
    /// The agent that got the comment; `None` when nobody works on the item any more.
    fn comment_item(
        &self,
        task: &TaskId,
        document: &str,
        item: &str,
        text: &str,
    ) -> ClientResult<Option<Author>> {
        let _ = (task, document, item, text);
        older_service()
    }
    /// The human read this version.
    fn mark_read(&self, task: &TaskId, name: &str, version: u32) -> ClientResult<()> {
        let _ = (task, name, version);
        older_service()
    }

    /// The questions of all the documents, the open ones first.
    fn task_questions(&self, task: &TaskId) -> ClientResult<Vec<TaskQuestion>> {
        let _ = task;
        older_service()
    }
    /// Answers, or changes an answer no agent has read.
    fn answer_question(
        &self,
        task: &TaskId,
        document: &str,
        question: &str,
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        let _ = (task, document, question, reply);
        older_service()
    }
    /// The same, to the question the human saw: refused with `question_changed` when its `mark`
    /// is not that one any more.
    fn answer_question_seen(
        &self,
        task: &TaskId,
        document: &str,
        (question, mark): (&str, Option<&str>),
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        let _ = mark;
        self.answer_question(task, document, question, reply)
    }

    fn react(&self, task: &TaskId, document: &str, reaction: &Reaction) -> ClientResult<Reacted> {
        let _ = (task, document, reaction);
        older_service()
    }
    fn undo_reaction(&self, task: &TaskId, made: &Made) -> ClientResult<()> {
        let _ = (task, made);
        older_service()
    }
    /// The last one first.
    fn private_notes(&self, task: &TaskId) -> ClientResult<Vec<PrivateNote>> {
        let _ = task;
        older_service()
    }
    fn delete_private_note(&self, task: &TaskId, note: &str) -> ClientResult<()> {
        let _ = (task, note);
        older_service()
    }

    /// The remarks not sent yet on the documents of the task, oldest first.
    fn remarks(&self, task: &TaskId) -> ClientResult<Vec<Remark>> {
        let _ = task;
        older_service()
    }
    fn add_remark(
        &self,
        task: &TaskId,
        document: &str,
        remark: &NewRemark,
    ) -> ClientResult<Remark> {
        let _ = (task, document, remark);
        older_service()
    }
    fn edit_remark(&self, task: &TaskId, remark: &str, text: &str) -> ClientResult<Remark> {
        let _ = (task, remark, text);
        older_service()
    }
    fn delete_remark(&self, task: &TaskId, remark: &str) -> ClientResult<()> {
        let _ = (task, remark);
        older_service()
    }
    /// All of them in one message to the author of the document.
    fn send_remarks(
        &self,
        task: &TaskId,
        document: &str,
        send: &SendRemarks,
    ) -> ClientResult<SentRemarks> {
        let _ = (task, document, send);
        older_service()
    }

    /// The Markdown files a run left unpublished.
    fn orphans(&self, task: &TaskId, execution: Option<&ExecutionId>) -> ClientResult<Vec<String>> {
        let _ = (task, execution);
        older_service()
    }
    fn publish_orphan(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
        path: &str,
    ) -> ClientResult<PublishedFile> {
        let _ = (task, execution, path);
        older_service()
    }
    /// It is not proposed again.
    fn ignore_orphan(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
        path: &str,
    ) -> ClientResult<()> {
        let _ = (task, execution, path);
        older_service()
    }
}

#[cfg(test)]
mod tests;
