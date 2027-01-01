//! What only the human can try, over all the tasks: one list, and the answers.
//!
//! [`TriesClient`] is a supertrait of [`super::ServiceClient`]; the HTTP and cached
//! implementations live here, the demo one in `mock/tries.rs`. A service older than the list
//! answers 404: there is nothing to try then, and it is never an error on the screen.

use honeypot_core::TaskId;
use reqwest::Method;

pub use honeypot_api::tries::{AnswerTry, OpenTry, TryAnswered};

use super::cache::{CachedClient, Key, Value};
use super::http::{HttpClient, segment};
use super::{ClientError, ClientResult, api};

pub trait TriesClient {
    /// The open ones of every task, the last asked first.
    fn tries(&self) -> ClientResult<Vec<OpenTry>> {
        Ok(Vec::new())
    }
    /// Says what the human saw, or undoes it. `id` is the one of the try in its document.
    fn answer_try(
        &self,
        task: &TaskId,
        document: &str,
        id: &str,
        answer: &AnswerTry,
    ) -> ClientResult<TryAnswered> {
        let _ = (task, document, id, answer);
        Err(ClientError::NotFound("tries".into()))
    }
}

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

impl TriesClient for HttpClient {
    fn tries(&self) -> ClientResult<Vec<OpenTry>> {
        match self.send_raw(Method::GET, "/tries", None)? {
            (404, _) => Ok(Vec::new()),
            (200..=299, text) => parse(&text),
            (status, text) => Err(api::error_from(status, &text)),
        }
    }

    fn answer_try(
        &self,
        task: &TaskId,
        document: &str,
        id: &str,
        answer: &AnswerTry,
    ) -> ClientResult<TryAnswered> {
        let (task, document, id) = (segment(task.as_str()), segment(document), segment(id));
        let path = format!("/tasks/{task}/documents/{document}/tries/{id}/answer");
        let body =
            serde_json::to_value(answer).map_err(|e| ClientError::BadResponse(e.to_string()))?;
        parse(&self.send(Method::POST, &path, Some(&body))?)
    }
}

impl TriesClient for CachedClient {
    fn tries(&self) -> ClientResult<Vec<OpenTry>> {
        self.read(Key::Tries, |v| match v {
            Value::Tries(tries) => Some(tries.clone()),
            _ => None,
        })
    }

    /// The points of the task may change with it.
    fn answer_try(
        &self,
        task: &TaskId,
        document: &str,
        id: &str,
        answer: &AnswerTry,
    ) -> ClientResult<TryAnswered> {
        self.wrote(self.inner().answer_try(task, document, id, answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visit::tests::{body_of, serve};
    use honeypot_core::{TryPlace, TryVerdict};

    const TRY: &str = r#"[{"task":"a/b","task_title":"Tabs","document":"report","id":"t1",
        "place":"phone","text":"Slide","asked_at":"2026-12-24T17:40:00Z"}]"#;

    #[test]
    fn the_list_is_read_and_an_older_service_has_none() {
        let (client, server) = serve("200 OK", TRY);
        let open = client.tries().unwrap();
        assert_eq!(
            (open[0].place, open[0].text.as_str()),
            (TryPlace::Phone, "Slide")
        );
        assert!(server.join().unwrap().starts_with("GET /api/v1/tries HTTP"));

        let (client, server) = serve("404 Not Found", "{}");
        assert!(client.tries().unwrap().is_empty());
        server.join().unwrap();
    }

    #[test]
    fn an_answer_goes_to_its_try() {
        let (client, server) = serve("200 OK", r#"{"point":3}"#);
        let wrong = AnswerTry {
            verdict: Some(TryVerdict::Ko),
            note: Some("It jumps".into()),
            text: None,
        };
        let said = client.answer_try(&"a/b".into(), "report", "t1", &wrong);
        assert_eq!(said.unwrap().point, Some(3));
        let asked = server.join().unwrap();
        let path = "POST /api/v1/tasks/a%2Fb/documents/report/tries/t1/answer HTTP";
        assert!(asked.starts_with(path), "{asked}");
        let body = serde_json::json!({ "verdict": "ko", "note": "It jumps" });
        assert_eq!(body_of(&asked), body);
    }
}
