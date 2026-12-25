//! The guided review (spec §8 "Reviewing the result"): the points of a run with their code, what
//! no point explains, and the answer of the human with what becomes of the points still open.
//!
//! What a review shows is the [`ReviewGuide`] of `honeypot-core`, as the service sends it. The
//! demo is in `mock/board/points/guide.rs`. Routes: `honeypot-service/API.md`, "Guided review".

use std::collections::BTreeMap;

use honeypot_core::answered::DeviceRef;
use honeypot_core::review_guide::{RequestCode, ReviewGuide};
use honeypot_core::{ExecutionId, FileChange, OpenChoice, RequestId, TaskId};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api;
use crate::cache::CachedClient;
use crate::http::{HttpClient, segment};
use crate::remote::signed;
use crate::{ClientError, ClientResult, DiffData, ReleasedLine, ReviewWords};

/// What goes with the answer to a guided review.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReviewDecision {
    #[serde(flatten)]
    pub words: ReviewWords,
    /// The documents they had before them: name -> version.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub documents: BTreeMap<String, u32>,
    /// The revision of the draft the words come from. The service refuses the answer
    /// (`draft_changed`) when another device wrote since, and empties the draft once it is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<u64>,
    /// With an approval: what becomes of [`ReviewGuide::open_points`]. Without it the service
    /// refuses the approval (`open_points`) when there are some.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<OpenChoice>,
}

impl ReviewDecision {
    fn body(&self, request: Value) -> Value {
        let mut body = request;
        if let (Some(body), Ok(Value::Object(words))) =
            (body.as_object_mut(), serde_json::to_value(self))
        {
            body.extend(words);
        }
        body
    }
}

/// What an approval did of the points.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Decided {
    /// Points the human had not looked at, accepted with the work.
    pub accepted: u32,
    /// `Some(SendBack)`: the work is not approved, the task goes on.
    pub open: Option<OpenChoice>,
    /// The task that took the points still open.
    pub follow_up: Option<TaskId>,
}

impl Decided {
    pub fn goes_on(&self) -> bool {
        self.open == Some(OpenChoice::SendBack)
    }
}

/// The answer to "approve and close". With [`Decided::goes_on`] the task is still open and
/// nothing was released.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ApprovedTask {
    #[serde(flatten)]
    pub decided: Decided,
    pub resources: Vec<ReleasedLine>,
}

fn unknown<T>() -> ClientResult<T> {
    Err(ClientError::NotFound("review".into()))
}

/// Every call reads the repositories or writes: off the UI thread. The defaults answer
/// "not found" (test clients).
pub trait GuideClient {
    /// Refused (`unknown_request`) when `request` is not the review that waits any more.
    fn review_guide(
        &self,
        execution: &ExecutionId,
        request: Option<&RequestId>,
    ) -> ClientResult<ReviewGuide> {
        let _ = (execution, request);
        unknown()
    }
    /// The changes of a request in one repository, from [`ReviewRequest::repos`] or
    /// [`ReviewRequest::since_agreed`]. Refused (`code_gone`) when that code is no longer kept.
    ///
    /// The changes of [`ReviewGuide::rest`] are in the diff of the whole run.
    ///
    /// [`ReviewRequest::repos`]: honeypot_core::review_guide::ReviewRequest::repos
    /// [`ReviewRequest::since_agreed`]: honeypot_core::review_guide::ReviewRequest::since_agreed
    fn request_diff(&self, execution: &ExecutionId, code: &RequestCode) -> ClientResult<DiffData> {
        let _ = (execution, code);
        unknown()
    }
    fn approve_review(
        &self,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<Decided> {
        let _ = (request, decision);
        unknown()
    }
    fn approve_task(
        &self,
        task: &TaskId,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<ApprovedTask> {
        let _ = (task, request, decision);
        unknown()
    }
    /// `points`: `None` for every point of the run the human wants done again. Those kept for
    /// the review always leave with them. All of it leaves, or nothing does.
    fn ask_corrections(
        &self,
        task: &TaskId,
        request: &RequestId,
        points: Option<&[u64]>,
        decision: &ReviewDecision,
    ) -> ClientResult<()> {
        let _ = (task, request, points, decision);
        unknown()
    }
    /// [`Self::approve_review`], recorded as the answer of `device`.
    fn approve_review_from(
        &self,
        device: &DeviceRef,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<Decided> {
        let _ = device;
        self.approve_review(request, decision)
    }
    /// [`Self::ask_corrections`], recorded as the answer of `device`.
    fn ask_corrections_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        request: &RequestId,
        points: Option<&[u64]>,
        decision: &ReviewDecision,
    ) -> ClientResult<()> {
        let _ = device;
        self.ask_corrections(task, request, points, decision)
    }
}

/// Longer addresses are refused on the way: the paths are left out then.
const MAX_QUERY: usize = 16 * 1024;

/// `None`: that code is gone.
fn diff_query(code: &RequestCode) -> Option<String> {
    let from = code.from.as_deref().filter(|_| !code.gone)?;
    let mut query = format!("from={}&repo={}", segment(from), segment(&code.repo));
    if let Some(to) = &code.to {
        query.push_str(&format!("&to={}", segment(to)));
    }
    // Naming the files leaves out what was changed by hand meanwhile. When some are not in the
    // list, all the changes are better than a part of them.
    if code.more_files > 0 {
        return Some(query);
    }
    let paths = code.files.iter().flat_map(|file| {
        let former = file.from.as_ref();
        let former = former.filter(|_| file.change == FileChange::Renamed);
        former.into_iter().chain([&file.path])
    });
    let paths: String = paths.map(|p| format!("&path={}", segment(p))).collect();
    if query.len() + paths.len() <= MAX_QUERY {
        query.push_str(&paths);
    }
    Some(query)
}

/// A service that has nothing to say, or an older one, answers without a body.
fn decided(text: &str) -> ClientResult<Decided> {
    match text.trim().is_empty() {
        true => Ok(Decided::default()),
        false => read(text),
    }
}

fn read<T: serde::de::DeserializeOwned>(text: &str) -> ClientResult<T> {
    serde_json::from_str(text).map_err(|e| ClientError::BadResponse(e.to_string()))
}

impl GuideClient for HttpClient {
    fn review_guide(
        &self,
        execution: &ExecutionId,
        request: Option<&RequestId>,
    ) -> ClientResult<ReviewGuide> {
        let mut path = format!("/executions/{}/review/guide", segment(execution.as_str()));
        if let Some(request) = request {
            path.push_str(&format!("?request={}", segment(request.as_str())));
        }
        read(&self.send(Method::GET, &path, None)?)
    }

    fn request_diff(&self, execution: &ExecutionId, code: &RequestCode) -> ClientResult<DiffData> {
        let query = diff_query(code).ok_or_else(|| ClientError::Api {
            code: "code_gone".into(),
            message: "the code of that time is gone".into(),
        })?;
        let path = format!("/executions/{}/diff?{query}", segment(execution.as_str()));
        Ok(api::parse_diff(&self.send(Method::GET, &path, None)?))
    }

    fn approve_review(
        &self,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<Decided> {
        let path = format!("/inbox/{}/answer", segment(request.as_str()));
        let body = decision.body(json!({ "kind": "approve" }));
        decided(&self.send(Method::POST, &path, Some(&body))?)
    }

    fn approve_task(
        &self,
        task: &TaskId,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<ApprovedTask> {
        let path = format!("/tasks/{}/approve-and-close", segment(task.as_str()));
        let body = decision.body(json!({ "request": request }));
        read(&self.send(Method::POST, &path, Some(&body))?)
    }

    fn ask_corrections(
        &self,
        task: &TaskId,
        request: &RequestId,
        points: Option<&[u64]>,
        decision: &ReviewDecision,
    ) -> ClientResult<()> {
        let path = format!("/tasks/{}/points/review", segment(task.as_str()));
        let mut body = json!({ "request": request });
        if let Some(points) = points {
            body["points"] = json!(points);
        }
        self.send(Method::POST, &path, Some(&decision.body(body)))?;
        Ok(())
    }

    fn approve_review_from(
        &self,
        device: &DeviceRef,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<Decided> {
        let path = format!("/inbox/{}/answer", segment(request.as_str()));
        let body = decision.body(signed(json!({ "kind": "approve" }), device));
        decided(&self.send(Method::POST, &path, Some(&body))?)
    }

    fn ask_corrections_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        request: &RequestId,
        points: Option<&[u64]>,
        decision: &ReviewDecision,
    ) -> ClientResult<()> {
        let path = format!("/tasks/{}/points/review", segment(task.as_str()));
        let mut body = signed(json!({ "request": request }), device);
        if let Some(points) = points {
            body["points"] = json!(points);
        }
        self.send(Method::POST, &path, Some(&decision.body(body)))?;
        Ok(())
    }
}

impl GuideClient for CachedClient {
    fn review_guide(
        &self,
        execution: &ExecutionId,
        request: Option<&RequestId>,
    ) -> ClientResult<ReviewGuide> {
        self.inner().review_guide(execution, request)
    }

    fn request_diff(&self, execution: &ExecutionId, code: &RequestCode) -> ClientResult<DiffData> {
        self.inner().request_diff(execution, code)
    }

    fn approve_review(
        &self,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<Decided> {
        self.wrote(self.inner().approve_review(request, decision))
    }

    fn approve_task(
        &self,
        task: &TaskId,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<ApprovedTask> {
        self.wrote(self.inner().approve_task(task, request, decision))
    }

    fn ask_corrections(
        &self,
        task: &TaskId,
        request: &RequestId,
        points: Option<&[u64]>,
        decision: &ReviewDecision,
    ) -> ClientResult<()> {
        self.wrote(
            self.inner()
                .ask_corrections(task, request, points, decision),
        )
    }

    fn approve_review_from(
        &self,
        device: &DeviceRef,
        request: &RequestId,
        decision: &ReviewDecision,
    ) -> ClientResult<Decided> {
        self.wrote(self.inner().approve_review_from(device, request, decision))
    }

    fn ask_corrections_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        request: &RequestId,
        points: Option<&[u64]>,
        decision: &ReviewDecision,
    ) -> ClientResult<()> {
        self.wrote(
            self.inner()
                .ask_corrections_from(device, task, request, points, decision),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::EditedFile;

    fn file(path: &str, from: Option<&str>) -> EditedFile {
        EditedFile {
            path: path.into(),
            from: from.map(str::to_owned),
            change: match from {
                Some(_) => FileChange::Renamed,
                None => FileChange::Modified,
            },
            added: 1,
            removed: 0,
        }
    }

    #[test]
    fn a_diff_names_its_snapshots_and_its_files() {
        let code = RequestCode {
            repo: "web app".into(),
            from: Some("refs/a".into()),
            to: Some("refs/b".into()),
            files: vec![file("src/a&b.rs", None), file("new.rs", Some("old.rs"))],
            ..RequestCode::default()
        };
        assert_eq!(
            diff_query(&code).unwrap(),
            "from=refs%2Fa&repo=web%20app&to=refs%2Fb&path=src%2Fa%26b.rs&path=old.rs&path=new.rs"
        );
        // Files are missing from the list, or it is too long: no file is named.
        let whole = "from=refs%2Fa&repo=web%20app&to=refs%2Fb";
        let more = RequestCode {
            more_files: 1,
            ..code.clone()
        };
        assert_eq!(diff_query(&more).unwrap(), whole);
        let long = RequestCode {
            files: vec![file(&"long".repeat(200), None); 60],
            ..code.clone()
        };
        assert_eq!(diff_query(&long).unwrap(), whole);
        let gone = RequestCode { gone: true, ..code };
        assert_eq!(diff_query(&gone), None);
    }

    #[test]
    fn only_what_was_said_goes_with_the_answer() {
        let request = json!({ "request": "r1" });
        assert_eq!(ReviewDecision::default().body(request.clone()), request);
        let decision = ReviewDecision {
            words: ReviewWords::seen(Some("abc".into())),
            documents: BTreeMap::from([("plan".into(), 2)]),
            draft: Some(3),
            open: Some(OpenChoice::NewTask),
        };
        assert_eq!(
            decision.body(request),
            json!({ "request": "r1", "seen": "abc", "documents": { "plan": 2 }, "draft": 3,
                "open": "new_task" })
        );
    }

    #[test]
    fn an_answer_without_a_body_decided_nothing() {
        assert_eq!(decided("").unwrap(), Decided::default());
        let said = decided(r#"{"accepted":2,"open":"new_task","follow_up":"t2"}"#).unwrap();
        assert_eq!((said.accepted, said.follow_up), (2, Some("t2".into())));
        let closed: ApprovedTask =
            read(r#"{"closed":false,"resources":[],"open":"send_back"}"#).unwrap();
        assert!(closed.decided.goes_on());
        // An older service.
        let older: ApprovedTask = read(r#"{"resources":[]}"#).unwrap();
        assert_eq!(older, ApprovedTask::default());
    }
}
