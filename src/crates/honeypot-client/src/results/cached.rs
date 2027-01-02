//! [`ResultsClient`](super::ResultsClient) of the cached client: reads from the snapshot.

use super::*;
use crate::ServiceClient;
use crate::cache::{CachedClient, Key, Value};
use honeypot_api::changes::{Change, Topic};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum ResultsKey {
    Result(TaskId, Option<ExecutionId>, Option<u32>),
    DocumentAt(TaskId, String, u32),
    Versions(TaskId, String),
    Questions(TaskId),
    PrivateNotes(TaskId),
    Remarks(TaskId),
    Orphans(TaskId, Option<ExecutionId>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ResultsValue {
    Result(Box<TaskResult>),
    DocumentAt(Box<DocumentDetail>),
    Versions(Vec<DocumentVersion>),
    Questions(Vec<TaskQuestion>),
    PrivateNotes(Vec<PrivateNote>),
    Remarks(Vec<Remark>),
    Orphans(Vec<String>),
}

pub(crate) fn fetch(client: &dyn ServiceClient, key: &ResultsKey) -> ClientResult<ResultsValue> {
    Ok(match key {
        ResultsKey::Result(task, execution, version) => {
            let target = ResultTarget {
                task: task.clone(),
                execution: execution.clone(),
                version: *version,
            };
            ResultsValue::Result(Box::new(client.result(&target)?))
        }
        ResultsKey::DocumentAt(task, name, version) => {
            ResultsValue::DocumentAt(Box::new(client.document_at(task, name, *version)?))
        }
        ResultsKey::Versions(task, name) => {
            ResultsValue::Versions(client.document_versions(task, name)?)
        }
        ResultsKey::Questions(task) => ResultsValue::Questions(client.task_questions(task)?),
        ResultsKey::PrivateNotes(task) => ResultsValue::PrivateNotes(client.private_notes(task)?),
        ResultsKey::Remarks(task) => ResultsValue::Remarks(client.remarks(task)?),
        ResultsKey::Orphans(task, execution) => {
            ResultsValue::Orphans(client.orphans(task, execution.as_ref())?)
        }
    })
}

/// Reads a value of the cache; the last argument is a variant of both enums.
macro_rules! cached {
    ($client:expr, $variant:ident($($key:expr),+)) => {
        $client.read(Key::Results(ResultsKey::$variant($($key),+)), |v| match v {
            Value::Results(ResultsValue::$variant(x)) => Some(x.clone()),
            _ => None,
        })
    };
}

impl CachedClient {
    /// The remarks are read again before it answers: the screen never shows those of before.
    fn wrote_remarks<T>(&self, task: &TaskId, result: ClientResult<T>) -> ClientResult<T> {
        let key = Key::Results(ResultsKey::Remarks(task.clone()));
        // Sent, they are a message to an agent of any run of the task.
        let change = Change::of(&[Topic::Talk, Topic::Work, Topic::Private]);
        self.wrote_shown(result, change, key)
    }
}

impl ResultsClient for CachedClient {
    fn result(&self, target: &ResultTarget) -> ClientResult<TaskResult> {
        let ResultTarget {
            task,
            execution,
            version,
        } = target.clone();
        cached!(self, Result(task, execution, version)).map(|r| *r)
    }

    fn document_at(&self, task: &TaskId, name: &str, version: u32) -> ClientResult<DocumentDetail> {
        cached!(self, DocumentAt(task.clone(), name.to_owned(), version)).map(|d| *d)
    }

    fn document_versions(&self, task: &TaskId, name: &str) -> ClientResult<Vec<DocumentVersion>> {
        cached!(self, Versions(task.clone(), name.to_owned()))
    }

    fn write_document(
        &self,
        task: &TaskId,
        name: &str,
        edit: &DocumentEdit,
    ) -> ClientResult<DocumentDetail> {
        self.wrote(self.inner().write_document(task, name, edit))
    }

    fn comment_item(
        &self,
        task: &TaskId,
        document: &str,
        item: &str,
        text: &str,
    ) -> ClientResult<Option<Author>> {
        self.wrote(self.inner().comment_item(task, document, item, text))
    }

    fn mark_read(&self, task: &TaskId, name: &str, version: u32) -> ClientResult<()> {
        self.wrote_task(
            task,
            &[Topic::Read],
            self.inner().mark_read(task, name, version),
        )
    }

    fn task_questions(&self, task: &TaskId) -> ClientResult<Vec<TaskQuestion>> {
        cached!(self, Questions(task.clone()))
    }

    fn answer_question(
        &self,
        task: &TaskId,
        document: &str,
        question: &str,
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        self.wrote(
            self.inner()
                .answer_question(task, document, question, reply),
        )
    }

    fn answer_question_seen(
        &self,
        task: &TaskId,
        document: &str,
        asked: (&str, Option<&str>),
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        let inner = self.inner();
        self.wrote(inner.answer_question_seen(task, document, asked, reply))
    }

    fn react(&self, task: &TaskId, document: &str, reaction: &Reaction) -> ClientResult<Reacted> {
        self.wrote(self.inner().react(task, document, reaction))
    }

    fn undo_reaction(&self, task: &TaskId, made: &Made) -> ClientResult<()> {
        self.wrote(self.inner().undo_reaction(task, made))
    }

    fn private_notes(&self, task: &TaskId) -> ClientResult<Vec<PrivateNote>> {
        cached!(self, PrivateNotes(task.clone()))
    }

    fn delete_private_note(&self, task: &TaskId, note: &str) -> ClientResult<()> {
        self.wrote_task(
            task,
            &[Topic::Private],
            self.inner().delete_private_note(task, note),
        )
    }

    fn remarks(&self, task: &TaskId) -> ClientResult<Vec<Remark>> {
        cached!(self, Remarks(task.clone()))
    }

    fn add_remark(
        &self,
        task: &TaskId,
        document: &str,
        remark: &NewRemark,
    ) -> ClientResult<Remark> {
        self.wrote_remarks(task, self.inner().add_remark(task, document, remark))
    }

    fn edit_remark(&self, task: &TaskId, remark: &str, text: &str) -> ClientResult<Remark> {
        self.wrote_remarks(task, self.inner().edit_remark(task, remark, text))
    }

    fn delete_remark(&self, task: &TaskId, remark: &str) -> ClientResult<()> {
        self.wrote_remarks(task, self.inner().delete_remark(task, remark))
    }

    fn send_remarks(
        &self,
        task: &TaskId,
        document: &str,
        send: &SendRemarks,
    ) -> ClientResult<SentRemarks> {
        self.wrote_remarks(task, self.inner().send_remarks(task, document, send))
    }

    fn orphans(&self, task: &TaskId, execution: Option<&ExecutionId>) -> ClientResult<Vec<String>> {
        cached!(self, Orphans(task.clone(), execution.cloned()))
    }

    fn publish_orphan(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
        path: &str,
    ) -> ClientResult<PublishedFile> {
        self.wrote(self.inner().publish_orphan(task, execution, path))
    }

    fn ignore_orphan(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
        path: &str,
    ) -> ClientResult<()> {
        self.wrote(self.inner().ignore_orphan(task, execution, path))
    }
}
