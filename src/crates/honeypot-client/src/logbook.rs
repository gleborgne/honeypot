//! The logbook of a task: its batches of work with what HoneyPot observed, the note written about
//! each, and the small texts the concierge writes when a person asks (`honeypot-service/API.md`).
//!
//! [`LogbookClient`] is a supertrait of [`super::ServiceClient`]; the HTTP and cached
//! implementations live here, the demo one in `mock/logbook.rs`. When the concierge cannot write,
//! the calls answer [`ClientError::ConciergeUnavailable`]: the facts are still there to show.

use std::time::Duration;

use honeypot_core::TaskId;
use honeypot_core::batch::{BatchId, BatchNote};
use honeypot_core::projection::{BatchEntry, Standing};
use jiff::Timestamp;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, api};

/// Longest wait for a text of the concierge: its slot, its session, and that of its fallback.
const WRITING_MAX: Duration = Duration::from_secs(100);

/// The latest batches of a task.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Logbook {
    /// Latest last.
    pub entries: Vec<BatchEntry>,
    /// Older ones, not given.
    #[serde(default)]
    pub more: u32,
    /// Where the task stands, in the words of the last note.
    #[serde(default)]
    pub standing: Option<Standing>,
    /// The batches whose note is being written.
    #[serde(default)]
    pub writing: Vec<BatchId>,
    /// Why the concierge writes no note now: a reason of [`ClientError::ConciergeUnavailable`].
    #[serde(default)]
    pub note_unavailable: Option<String>,
}

/// What happened since a moment, over all the tasks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhatHappened {
    pub since: Timestamp,
    /// At most three sentences of the concierge. Empty: nothing happened.
    pub lines: Vec<String>,
    /// The tasks they are about.
    pub tasks: Vec<TaskId>,
    /// Tasks where something happened that the sentences do not cover.
    #[serde(default)]
    pub left_out: usize,
}

/// A pasted text cut into points. Nothing is created yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitText {
    pub points: Vec<String>,
    /// Points that were refused: to read the text again.
    #[serde(default)]
    pub dropped: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestText {
    pub title: String,
    pub body: String,
}

pub trait LogbookClient {
    /// Empty when the service is older than the logbook.
    fn logbook(&self, task: &TaskId) -> ClientResult<Logbook> {
        let _ = task;
        Ok(Logbook::default())
    }
    /// The human writes the note of a batch.
    fn write_note(
        &self,
        task: &TaskId,
        batch: &BatchId,
        note: &BatchNote,
    ) -> ClientResult<BatchEntry> {
        let _ = (task, note);
        Err(ClientError::NotFound(batch.to_string()))
    }
    /// The concierge writes the note again. Without `force`, one the human wrote is refused
    /// (`edited_by_human`).
    fn redo_note(&self, task: &TaskId, batch: &BatchId, force: bool) -> ClientResult<BatchEntry> {
        let _ = (task, force);
        Err(ClientError::NotFound(batch.to_string()))
    }
    /// "What happened?" since the last visit, or since a moment.
    fn what_happened(&self, since: Option<Timestamp>) -> ClientResult<WhatHappened> {
        let _ = since;
        Err(ClientError::NotFound("concierge/since".into()))
    }
    /// One sentence on what changed between two versions of a document; `None`: nothing did.
    fn explain_versions(
        &self,
        task: &TaskId,
        document: &str,
        from: u32,
        to: u32,
    ) -> ClientResult<Option<String>> {
        let _ = (task, from, to);
        Err(ClientError::NotFound(document.to_owned()))
    }
    /// Cuts a long text into points, for the person to confirm: nothing is created.
    fn split_into_points(&self, task: &TaskId, text: &str) -> ClientResult<SplitText> {
        let _ = text;
        Err(ClientError::NotFound(task.to_string()))
    }
    /// The text of a pull request, from the logbook, in `language` (`fr`, `en`). `again`: another
    /// one than the text the service keeps.
    fn pull_request_text(
        &self,
        task: &TaskId,
        language: &str,
        again: bool,
    ) -> ClientResult<PullRequestText> {
        let _ = (language, again);
        Err(ClientError::NotFound(task.to_string()))
    }
}

// ---------------------------------------------------------------- HTTP

fn read<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

fn of_task(task: &TaskId, rest: &str) -> String {
    format!("/tasks/{}/{rest}", segment(task.as_str()))
}

fn of_batch(task: &TaskId, batch: &BatchId) -> String {
    of_task(task, &format!("logbook/{}", segment(batch.as_str())))
}

/// A call that waits for the concierge.
fn written<T: DeserializeOwned>(client: &HttpClient, path: &str, body: &Json) -> ClientResult<T> {
    read(&client.send_within(Method::POST, path, Some(body), WRITING_MAX)?)
}

impl LogbookClient for HttpClient {
    fn logbook(&self, task: &TaskId) -> ClientResult<Logbook> {
        match self.send_raw(Method::GET, &of_task(task, "logbook"), None)? {
            (200..=299, text) => read(&text),
            // No such route: the 404 of an unknown task has a body.
            (404, text) if text.trim().is_empty() => Ok(Logbook::default()),
            (status, text) => Err(api::error_from(status, &text)),
        }
    }

    fn write_note(
        &self,
        task: &TaskId,
        batch: &BatchId,
        note: &BatchNote,
    ) -> ClientResult<BatchEntry> {
        read(&self.send(Method::PUT, &of_batch(task, batch), Some(&json!(note)))?)
    }

    fn redo_note(&self, task: &TaskId, batch: &BatchId, force: bool) -> ClientResult<BatchEntry> {
        let path = format!("{}/redo", of_batch(task, batch));
        written(self, &path, &json!({ "force": force }))
    }

    fn what_happened(&self, since: Option<Timestamp>) -> ClientResult<WhatHappened> {
        written(self, "/concierge/since", &json!({ "since": since }))
    }

    fn explain_versions(
        &self,
        task: &TaskId,
        document: &str,
        from: u32,
        to: u32,
    ) -> ClientResult<Option<String>> {
        let path = of_task(task, &format!("documents/{}/explain", segment(document)));
        let answer: Json = written(self, &path, &json!({ "from": from, "to": to }))?;
        Ok(answer["text"].as_str().map(str::to_owned))
    }

    fn split_into_points(&self, task: &TaskId, text: &str) -> ClientResult<SplitText> {
        written(
            self,
            &of_task(task, "points/split"),
            &json!({ "text": text }),
        )
    }

    fn pull_request_text(
        &self,
        task: &TaskId,
        language: &str,
        again: bool,
    ) -> ClientResult<PullRequestText> {
        let wanted = json!({ "language": language, "again": again });
        written(self, &of_task(task, "pull-request-text"), &wanted)
    }
}

// ---------------------------------------------------------------- cache

/// The texts of the concierge go straight through (they block: off the UI thread); the service
/// keeps those it wrote.
impl LogbookClient for CachedClient {
    fn logbook(&self, task: &TaskId) -> ClientResult<Logbook> {
        self.read(Key::Logbook(task.clone()), |v| match v {
            Value::Logbook(logbook) => Some(logbook.as_ref().clone()),
            _ => None,
        })
    }

    fn write_note(
        &self,
        task: &TaskId,
        batch: &BatchId,
        note: &BatchNote,
    ) -> ClientResult<BatchEntry> {
        self.wrote(self.inner().write_note(task, batch, note))
    }

    fn redo_note(&self, task: &TaskId, batch: &BatchId, force: bool) -> ClientResult<BatchEntry> {
        self.wrote(self.inner().redo_note(task, batch, force))
    }

    fn what_happened(&self, since: Option<Timestamp>) -> ClientResult<WhatHappened> {
        self.inner().what_happened(since)
    }

    fn explain_versions(
        &self,
        task: &TaskId,
        document: &str,
        from: u32,
        to: u32,
    ) -> ClientResult<Option<String>> {
        self.inner().explain_versions(task, document, from, to)
    }

    fn split_into_points(&self, task: &TaskId, text: &str) -> ClientResult<SplitText> {
        self.inner().split_into_points(task, text)
    }

    fn pull_request_text(
        &self,
        task: &TaskId,
        language: &str,
        again: bool,
    ) -> ClientResult<PullRequestText> {
        self.inner().pull_request_text(task, language, again)
    }
}

#[cfg(test)]
mod tests;
