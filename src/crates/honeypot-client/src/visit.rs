//! What is new since the human last looked: the visit mark the service keeps for the app and the
//! phones (`honeypot_core::Visit`).
//!
//! [`VisitClient`] is a supertrait of [`super::ServiceClient`]; the HTTP and cached
//! implementations live here, the demo one in `mock/visit.rs`. A service older than the mark
//! answers 404: nothing is new then, and it is never an error on the screen.

use honeypot_core::{TaskId, Visit};
use jiff::Timestamp;
use reqwest::Method;
use serde_json::{Value as Json, json};

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, api};

pub trait VisitClient {
    /// Where the visit stands. `None`: the service keeps no mark (an older one).
    fn visit(&self) -> ClientResult<Option<Visit>> {
        Ok(None)
    }
    /// The app is in view: to say every minute while it is.
    fn present(&self) -> ClientResult<()> {
        Ok(())
    }
    /// "I saw everything": nothing is new any more. Answers the mark it replaces, to undo it
    /// with [`Self::put_visit`]; `None` when the service keeps no mark.
    fn seen(&self) -> ClientResult<Option<Timestamp>> {
        Ok(None)
    }
    /// Puts the mark back where it was.
    fn put_visit(&self, mark: Timestamp) -> ClientResult<()> {
        let _ = mark;
        Err(ClientError::NotFound("visit".into()))
    }
    fn summary_seen(&self, _task: &TaskId, _mark: Timestamp) -> ClientResult<()> {
        Ok(())
    }
    /// The human opened this task: nothing older is new in it.
    fn task_opened(&self, task: &TaskId) -> ClientResult<()> {
        let _ = task;
        Ok(())
    }
}

// ---------------------------------------------------------------- HTTP

const PATH: &str = "/visit";

/// One call; `None` when the service does not know the route.
fn call(
    client: &HttpClient,
    method: Method,
    path: &str,
    body: Option<&Json>,
) -> ClientResult<Option<String>> {
    match client.send_raw(method, path, body)? {
        (404, _) => Ok(None),
        (200..=299, text) => Ok(Some(text)),
        (status, text) => Err(api::error_from(status, &text)),
    }
}

/// The mark before `POST /visit/seen`: `old_mark` beside the new visit, else the visit as it was,
/// or the mark alone.
fn old_mark(text: &str) -> ClientResult<Timestamp> {
    let answer: Json =
        serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))?;
    let mark = match &answer {
        Json::String(mark) => Some(mark.as_str()),
        other => (other["old_mark"].as_str()).or_else(|| other["mark"].as_str()),
    };
    mark.and_then(|mark| mark.parse().ok())
        .ok_or_else(|| ClientError::BadResponse("visit/seen: no mark".into()))
}

impl VisitClient for HttpClient {
    fn visit(&self) -> ClientResult<Option<Visit>> {
        call(self, Method::GET, PATH, None)?
            .map(|text| serde_json::from_str(&text))
            .transpose()
            .map_err(|e| ClientError::BadResponse(e.to_string()))
    }

    fn present(&self) -> ClientResult<()> {
        call(self, Method::POST, "/visit/present", Some(&json!({}))).map(drop)
    }

    fn seen(&self) -> ClientResult<Option<Timestamp>> {
        call(self, Method::POST, "/visit/seen", Some(&json!({})))?
            .map(|text| old_mark(&text))
            .transpose()
    }

    fn put_visit(&self, mark: Timestamp) -> ClientResult<()> {
        self.send(Method::PUT, PATH, Some(&json!({ "mark": mark })))
            .map(drop)
    }

    fn summary_seen(&self, task: &TaskId, mark: Timestamp) -> ClientResult<()> {
        let path = format!("/tasks/{}/summary-seen", segment(task.as_str()));
        call(self, Method::POST, &path, Some(&json!({"mark": mark}))).map(drop)
    }

    fn task_opened(&self, task: &TaskId) -> ClientResult<()> {
        let path = format!("/tasks/{}/opened", segment(task.as_str()));
        call(self, Method::POST, &path, Some(&json!({}))).map(drop)
    }
}

// ---------------------------------------------------------------- cache

/// Only the visit is read again after these calls: the tasks did not change.
impl VisitClient for CachedClient {
    fn visit(&self) -> ClientResult<Option<Visit>> {
        self.read(Key::Visit, |v| match v {
            Value::Visit(visit) => Some(visit.clone()),
            _ => None,
        })
    }

    fn present(&self) -> ClientResult<()> {
        self.inner().present()
    }

    fn seen(&self) -> ClientResult<Option<Timestamp>> {
        self.wrote_only(Key::Visit, self.inner().seen())
    }

    fn put_visit(&self, mark: Timestamp) -> ClientResult<()> {
        self.wrote_only(Key::Visit, self.inner().put_visit(mark))
    }

    fn summary_seen(&self, task: &TaskId, mark: Timestamp) -> ClientResult<()> {
        self.wrote_only(Key::Visit, self.inner().summary_seen(task, mark))
    }

    fn task_opened(&self, task: &TaskId) -> ClientResult<()> {
        self.wrote_only(Key::Visit, self.inner().task_opened(task))
    }
}

#[cfg(test)]
pub(crate) mod tests;
