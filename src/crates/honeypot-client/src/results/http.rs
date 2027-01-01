//! [`ResultsClient`](super::ResultsClient) over the service's HTTP API.

use std::time::Duration;

use honeypot_core::answered::DeviceRef;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::*;
use crate::http::{HttpClient, segment};
use crate::remote::signed;

/// A question to an author that finished may create its folder again, with the setup of the
/// repository.
const ASK_TIMEOUT: Duration = Duration::from_secs(11 * 60);

fn task_path(task: &TaskId) -> String {
    format!("/tasks/{}", segment(task.as_str()))
}

fn document_path(task: &TaskId, name: &str) -> String {
    format!("{}/documents/{}", task_path(task), segment(name))
}

fn parse<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

/// The body of a write, from one of the types of this module.
fn body(value: &impl Serialize) -> ClientResult<Value> {
    serde_json::to_value(value).map_err(|e| ClientError::BadResponse(e.to_string()))
}

fn result_path(target: &ResultTarget) -> String {
    let execution = target.execution.as_ref();
    let query: Vec<String> = [
        execution.map(|run| format!("execution={}", segment(run.as_str()))),
        target.version.map(|version| format!("version={version}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let path = format!("{}/result", task_path(&target.task));
    match query.is_empty() {
        true => path,
        false => format!("{path}?{}", query.join("&")),
    }
}

impl HttpClient {
    /// `device`: the phone that answers.
    pub(crate) fn answer_document(
        &self,
        device: Option<&DeviceRef>,
        task: &TaskId,
        document: &str,
        (question, mark): (&str, Option<&str>),
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        let path = format!(
            "{}/questions/{}/answer",
            document_path(task, document),
            segment(question)
        );
        let mut answer = body(reply)?;
        if let Some(mark) = mark {
            answer["mark"] = mark.into();
        }
        if let Some(device) = device {
            answer = signed(answer, device);
        }
        parse(&self.send(Method::POST, &path, Some(&answer))?)
    }

    pub(crate) fn send_answers(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        send: &SendAnswers,
    ) -> ClientResult<()> {
        let path = format!("{}/answers", task_path(task));
        let answers = signed(body(send)?, device);
        self.send_within(Method::POST, &path, Some(&answers), ASK_TIMEOUT)
            .map(drop)
    }
}

impl ResultsClient for HttpClient {
    fn result(&self, target: &ResultTarget) -> ClientResult<TaskResult> {
        self.get(&result_path(target))
    }

    fn document_at(&self, task: &TaskId, name: &str, version: u32) -> ClientResult<DocumentDetail> {
        self.get(&format!("{}?version={version}", document_path(task, name)))
    }

    fn document_versions(&self, task: &TaskId, name: &str) -> ClientResult<Vec<DocumentVersion>> {
        self.get(&format!("{}/versions", document_path(task, name)))
    }

    fn write_document(
        &self,
        task: &TaskId,
        name: &str,
        edit: &DocumentEdit,
    ) -> ClientResult<DocumentDetail> {
        let path = document_path(task, name);
        parse(&self.send(Method::PUT, &path, Some(&body(edit)?))?)
    }

    fn comment_item(
        &self,
        task: &TaskId,
        document: &str,
        item: &str,
        text: &str,
    ) -> ClientResult<Option<Author>> {
        #[derive(Deserialize)]
        struct Commented {
            delivered_to: Option<Author>,
        }
        let path = format!(
            "{}/items/{}/comments",
            document_path(task, document),
            segment(item)
        );
        let text = self.send(Method::POST, &path, Some(&json!({ "text": text })))?;
        Ok(parse::<Commented>(&text)?.delivered_to)
    }

    fn mark_read(&self, task: &TaskId, name: &str, version: u32) -> ClientResult<()> {
        let path = format!("{}/read", document_path(task, name));
        self.send(Method::POST, &path, Some(&json!({ "version": version })))
            .map(drop)
    }

    fn task_questions(&self, task: &TaskId) -> ClientResult<Vec<TaskQuestion>> {
        self.get(&format!("{}/questions", task_path(task)))
    }

    fn answer_question(
        &self,
        task: &TaskId,
        document: &str,
        question: &str,
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        self.answer_question_seen(task, document, (question, None), reply)
    }

    fn answer_question_seen(
        &self,
        task: &TaskId,
        document: &str,
        asked: (&str, Option<&str>),
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        self.answer_document(None, task, document, asked, reply)
    }

    fn react(&self, task: &TaskId, document: &str, reaction: &Reaction) -> ClientResult<Reacted> {
        let path = format!("{}/reactions", document_path(task, document));
        parse(&self.send_within(Method::POST, &path, Some(&body(reaction)?), ASK_TIMEOUT)?)
    }

    fn undo_reaction(&self, task: &TaskId, made: &Made) -> ClientResult<()> {
        let path = format!("{}/reactions/undo", task_path(task));
        self.send(Method::POST, &path, Some(&body(made)?)).map(drop)
    }

    fn private_notes(&self, task: &TaskId) -> ClientResult<Vec<PrivateNote>> {
        self.get(&format!("{}/private-notes", task_path(task)))
    }

    fn delete_private_note(&self, task: &TaskId, note: &str) -> ClientResult<()> {
        let path = format!("{}/private-notes/{}", task_path(task), segment(note));
        self.send(Method::DELETE, &path, None).map(drop)
    }

    fn remarks(&self, task: &TaskId) -> ClientResult<Vec<Remark>> {
        self.get(&format!("{}/remarks", task_path(task)))
    }

    fn add_remark(
        &self,
        task: &TaskId,
        document: &str,
        remark: &NewRemark,
    ) -> ClientResult<Remark> {
        let path = format!("{}/remarks", document_path(task, document));
        parse(&self.send(Method::POST, &path, Some(&body(remark)?))?)
    }

    fn edit_remark(&self, task: &TaskId, remark: &str, text: &str) -> ClientResult<Remark> {
        let path = format!("{}/remarks/{}", task_path(task), segment(remark));
        parse(&self.send(Method::PUT, &path, Some(&json!({ "text": text })))?)
    }

    fn delete_remark(&self, task: &TaskId, remark: &str) -> ClientResult<()> {
        let path = format!("{}/remarks/{}", task_path(task), segment(remark));
        self.send(Method::DELETE, &path, None).map(drop)
    }

    fn send_remarks(
        &self,
        task: &TaskId,
        document: &str,
        send: &SendRemarks,
    ) -> ClientResult<SentRemarks> {
        let path = format!("{}/remarks/send", document_path(task, document));
        parse(&self.send_within(Method::POST, &path, Some(&body(send)?), ASK_TIMEOUT)?)
    }

    fn orphans(&self, task: &TaskId, execution: Option<&ExecutionId>) -> ClientResult<Vec<String>> {
        let path = format!("{}/orphans", task_path(task));
        match execution {
            Some(run) => self.get(&format!("{path}?execution={}", segment(run.as_str()))),
            None => self.get(&path),
        }
    }

    fn publish_orphan(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
        path: &str,
    ) -> ClientResult<PublishedFile> {
        self.post(
            &format!("{}/orphans/publish", task_path(task)),
            &json!({ "path": path, "execution": execution }),
        )
    }

    fn ignore_orphan(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
        path: &str,
    ) -> ClientResult<()> {
        self.send(
            Method::POST,
            &format!("{}/orphans/ignore", task_path(task)),
            Some(&json!({ "path": path, "execution": execution })),
        )
        .map(drop)
    }
}
