//! [`PointsClient`](super::PointsClient) over the service's HTTP API.

use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::*;
use crate::api;
use crate::http::{HttpClient, segment};

fn task_path(task: &TaskId) -> String {
    format!("/tasks/{}", segment(task.as_str()))
}

fn points_path(task: &TaskId, rest: impl std::fmt::Display) -> String {
    format!("{}/points/{rest}", task_path(task))
}

fn private_path(task: &TaskId, id: &str) -> String {
    format!("{}/private-points/{}", task_path(task), segment(id))
}

fn parse<T: DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

fn body(value: &impl Serialize) -> ClientResult<Value> {
    serde_json::to_value(value).map_err(|e| ClientError::BadResponse(e.to_string()))
}

/// The answer to a write of the draft. A refusal because another device wrote holds what is there.
fn draft_saved(status: u16, text: &str) -> ClientResult<DraftSaved> {
    #[derive(Deserialize)]
    struct Refusal {
        error: Kept,
    }
    #[derive(Deserialize)]
    struct Kept {
        code: String,
        draft: ReviewDraft,
    }
    if (200..300).contains(&status) {
        return parse(text).map(DraftSaved::Saved);
    }
    match serde_json::from_str::<Refusal>(text) {
        Ok(Refusal { error }) if error.code == "draft_changed" => {
            Ok(DraftSaved::Changed(error.draft))
        }
        _ => Err(api::error_from(status, text)),
    }
}

#[derive(Deserialize)]
struct NewTask {
    task: TaskId,
}

impl HttpClient {
    fn write<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &Value,
    ) -> ClientResult<T> {
        parse(&self.send(method, path, Some(body))?)
    }

    /// A write that answers nothing.
    fn tell(&self, method: Method, path: &str, body: Option<&Value>) -> ClientResult<()> {
        self.send(method, path, body).map(|_| ())
    }
}

impl PointsClient for HttpClient {
    fn new_point(&self, task: &TaskId, point: &NewPoint) -> ClientResult<PointView> {
        let path = format!("{}/points", task_path(task));
        self.write(Method::POST, &path, &body(point)?)
    }

    fn edit_point(&self, task: &TaskId, id: u64, edit: &PointEdit) -> ClientResult<PointView> {
        self.write(Method::PATCH, &points_path(task, id), &body(edit)?)
    }

    fn delete_point(&self, task: &TaskId, id: u64) -> ClientResult<()> {
        self.tell(Method::DELETE, &points_path(task, id), None)
    }

    fn take_back_point(&self, task: &TaskId, id: u64) -> ClientResult<()> {
        let path = points_path(task, format_args!("{id}/take-back"));
        self.tell(Method::POST, &path, None)
    }

    fn drop_point(&self, task: &TaskId, id: u64, reason: Option<&str>) -> ClientResult<()> {
        let path = points_path(task, format_args!("{id}/drop"));
        self.tell(Method::POST, &path, Some(&json!({ "reason": reason })))
    }

    fn restore_point(&self, task: &TaskId, id: u64) -> ClientResult<PointView> {
        let path = points_path(task, format_args!("{id}/restore"));
        parse(&self.send(Method::POST, &path, None)?)
    }

    fn judge_point(&self, task: &TaskId, id: u64, says: &Judgement) -> ClientResult<PointView> {
        let path = points_path(task, format_args!("{id}/judge"));
        self.write(Method::POST, &path, &body(says)?)
    }

    fn order_points(&self, task: &TaskId, ids: &[u64]) -> ClientResult<()> {
        let path = points_path(task, "order");
        self.tell(Method::PUT, &path, Some(&json!({ "ids": ids })))
    }

    fn promise_points(
        &self,
        task: &TaskId,
        ids: &[u64],
        to: Option<PointPromise>,
    ) -> ClientResult<()> {
        let path = points_path(task, "promise");
        self.tell(Method::PUT, &path, Some(&json!({ "ids": ids, "to": to })))
    }

    fn points_route(&self, task: &TaskId) -> ClientResult<Option<PointsRoute>> {
        self.get(&points_path(task, "route"))
    }

    fn send_points(
        &self,
        task: &TaskId,
        ids: &[u64],
        to: Option<&AgentRef>,
    ) -> ClientResult<PointsRoute> {
        let path = points_path(task, "send");
        self.write(Method::POST, &path, &json!({ "ids": ids, "to": to }))
    }

    fn points_to_task(
        &self,
        task: &TaskId,
        ids: &[u64],
        title: Option<&str>,
    ) -> ClientResult<TaskId> {
        let path = points_path(task, "to-task");
        let made: NewTask =
            self.write(Method::POST, &path, &json!({ "ids": ids, "title": title }))?;
        Ok(made.task)
    }

    fn private_points(&self, task: &TaskId) -> ClientResult<Vec<PrivatePoint>> {
        self.get(&format!("{}/private-points", task_path(task)))
    }

    fn add_private_point(
        &self,
        task: &TaskId,
        text: &str,
        place: Option<&PointPlace>,
    ) -> ClientResult<PrivatePoint> {
        let path = format!("{}/private-points", task_path(task));
        self.write(
            Method::POST,
            &path,
            &json!({ "text": text, "place": place }),
        )
    }

    fn edit_private_point(
        &self,
        task: &TaskId,
        id: &str,
        text: &str,
        place: Option<&PointPlace>,
    ) -> ClientResult<PrivatePoint> {
        let words = json!({ "text": text, "place": place });
        self.write(Method::PUT, &private_path(task, id), &words)
    }

    fn delete_private_point(&self, task: &TaskId, id: &str) -> ClientResult<()> {
        self.tell(Method::DELETE, &private_path(task, id), None)
    }

    fn share_private_point(
        &self,
        task: &TaskId,
        id: &str,
        review: bool,
    ) -> ClientResult<PointView> {
        let path = format!("{}/share", private_path(task, id));
        self.write(Method::POST, &path, &json!({ "review": review }))
    }

    fn review_draft(&self, task: &TaskId) -> ClientResult<ReviewDraft> {
        self.get(&format!("{}/review-draft", task_path(task)))
    }

    fn save_review_draft(&self, task: &TaskId, draft: &ReviewDraft) -> ClientResult<DraftSaved> {
        let path = format!("{}/review-draft", task_path(task));
        let (status, text) = self.send_raw(Method::PUT, &path, Some(&body(draft)?))?;
        draft_saved(status, &text)
    }

    fn empty_review_draft(&self, task: &TaskId, revision: u64) -> ClientResult<DraftSaved> {
        let path = format!("{}/review-draft?revision={revision}", task_path(task));
        let (status, text) = self.send_raw(Method::DELETE, &path, None)?;
        draft_saved(status, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As `honeypot-service/API.md` writes them.
    #[test]
    fn the_bodies_and_the_route_are_those_of_the_service() {
        let edit = PointEdit {
            text: "Logo".into(),
            ..PointEdit::default()
        };
        assert_eq!(body(&edit).unwrap(), json!({ "text": "Logo" }));
        let good = Judgement {
            good: true,
            ..Judgement::default()
        };
        assert_eq!(body(&good).unwrap(), json!({ "good": true }));

        let route: Option<PointsRoute> = parse(
            r#"{"to":{"execution":"e1","agent":"dev-1","label":"Dev"},"when":"end_of_turn"}"#,
        )
        .unwrap();
        let route = route.unwrap();
        assert_eq!(
            (route.when, route.to.label.as_str()),
            (When::EndOfTurn, "Dev")
        );
        assert_eq!(route.to.agent.agent, "dev-1");
        assert_eq!(parse::<Option<PointsRoute>>("null").unwrap(), None);
    }

    #[test]
    fn a_draft_another_device_wrote_comes_back_instead_of_an_error() {
        let saved = draft_saved(200, r#"{"revision":4,"message":"Mine","comments":[]}"#);
        assert!(matches!(saved, Ok(DraftSaved::Saved(d)) if d.revision == 4));

        let refused = r#"{"error":{"code":"draft_changed","message":"…",
            "draft":{"revision":7,"message":"Theirs","comments":[]}}}"#;
        let changed = draft_saved(409, refused);
        assert!(matches!(changed, Ok(DraftSaved::Changed(d)) if d.message == "Theirs"));

        let other = draft_saved(409, r#"{"error":{"code":"task_closed","message":"…"}}"#);
        assert!(matches!(other, Err(ClientError::Api { code, .. }) if code == "task_closed"));
    }
}
