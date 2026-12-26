//! The code behind a review (spec §8 "Reviewing the result"): what was changed by hand while it
//! waits, and what changed since the last review.

use honeypot_core::{ExecutionId, RepoEdits, RequestId, ReviewNote, TaskId};
use jiff::Timestamp;
use reqwest::Method;
use serde::{Deserialize, Deserializer, Serialize};

use crate::api;
use crate::cache::CachedClient;
use crate::http::{HttpClient, segment};
use crate::{ClientError, ClientResult, DiffData, ReviewView};

/// `GET /executions/{e}/review`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ReviewCode {
    /// The review or question that waits.
    pub request: Option<RequestId>,
    /// To send back with the answer: the service refuses it when the code changed since.
    pub revision: Option<String>,
    /// The run works directly on the branch: another program may have made these edits.
    pub shared: bool,
    /// Asking for corrections takes the code back: the edits are put aside.
    pub puts_aside: bool,
    /// What changed since the review began to wait, by repository.
    pub hand_edits: Vec<RepoEdits>,
    /// All that asking for corrections takes out of the code: these edits, and those made
    /// before the review opened again. Empty when the code stays.
    /// A service that does not send it: what [`Self::puts_aside`] says of `hand_edits`.
    pub leaves_code: Vec<RepoEdits>,
    pub last_review: Option<LastReview>,
}

impl ReviewCode {
    /// Whether the two were read on the same state of the code, for the same request.
    pub fn is_same(&self, other: &Self) -> bool {
        self.revision == other.revision && self.request == other.request
    }
}

/// The last time the human answered a review of this run.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LastReview {
    pub at: Timestamp,
    pub message: Option<String>,
    pub comments: Vec<ReviewNote>,
    /// What each repository is compared with in `diff`.
    pub repos: Vec<RepoSince>,
    #[serde(deserialize_with = "diff_text")]
    pub diff: DiffData,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RepoSince {
    pub repo: String,
    pub base: ReviewBase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewBase {
    LastReview,
    /// The code of that review is no longer kept: all the changes are there.
    Gone,
    /// The branch was rebased, reset or switched since: all the changes are there.
    Rewritten,
}

/// Reads the answer of the service. An absent `leaves_code` is not an empty one: an older service
/// only says that corrections put the edits aside.
fn read(text: &str) -> Result<ReviewCode, serde_json::Error> {
    let answer: serde_json::Value = serde_json::from_str(text)?;
    let said = answer.get("leaves_code").is_some();
    let mut code: ReviewCode = serde_json::from_value(answer)?;
    if !said && code.puts_aside {
        code.leaves_code.clone_from(&code.hand_edits);
    }
    Ok(code)
}

fn diff_text<'de, D: Deserializer<'de>>(from: D) -> Result<DiffData, D::Error> {
    Ok(api::parse_diff(&String::deserialize(from)?))
}

/// What goes with an answer to a review, beside the answer itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReviewWords {
    /// [`ReviewCode::revision`] the human had before them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
    /// What they wrote beside the comments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<ReviewNote>,
}

impl ReviewWords {
    pub fn seen(revision: Option<String>) -> Self {
        Self {
            seen: revision,
            ..Self::default()
        }
    }

    /// Adds them to the body of a call.
    pub(crate) fn join(&self, mut body: serde_json::Value) -> serde_json::Value {
        if let (Some(body), Ok(serde_json::Value::Object(words))) =
            (body.as_object_mut(), serde_json::to_value(self))
        {
            body.extend(words);
        }
        body
    }
}

/// Defaults answer "not found" (clients that do not know this call).
pub trait ReviewClient {
    /// The state of the code now. It reads the repositories: call it off the UI thread.
    fn review_code(&self, execution: &ExecutionId) -> ClientResult<ReviewCode> {
        let _ = execution;
        Err(ClientError::NotFound("review".into()))
    }

    /// The review with its code and its changes read together, now: never what was read before.
    /// Fails when one of them cannot be read, or when the code moves all the while: the revision
    /// it gives is always the one of the changes it gives.
    fn review_now(&self, task: &TaskId) -> ClientResult<ReviewView> {
        let _ = task;
        Err(ClientError::NotFound("review".into()))
    }
}

impl ReviewClient for HttpClient {
    fn review_code(&self, execution: &ExecutionId) -> ClientResult<ReviewCode> {
        let path = format!("/executions/{}/review", segment(execution.as_str()));
        let text = self.send(Method::GET, &path, None)?;
        read(&text).map_err(|e| ClientError::BadResponse(e.to_string()))
    }

    fn review_now(&self, task: &TaskId) -> ClientResult<ReviewView> {
        self.review_as_one(task)
    }
}

impl ReviewClient for CachedClient {
    fn review_code(&self, execution: &ExecutionId) -> ClientResult<ReviewCode> {
        self.inner().review_code(execution)
    }

    fn review_now(&self, task: &TaskId) -> ClientResult<ReviewView> {
        self.read_review_now(task)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::{FileChange, NoteLines, NoteSide};
    use serde_json::json;

    #[test]
    fn the_answer_of_the_service_is_read() {
        let code: ReviewCode = serde_json::from_value(json!({
            "request": "r1",
            "revision": "abc",
            "shared": true,
            "puts_aside": false,
            "hand_edits": [{ "repo": "web", "files": [
                { "path": "b.rs", "from": "a.rs", "change": "renamed", "added": 1, "removed": 2 }
            ] }],
            "last_review": {
                "at": "2026-12-24T10:00:00Z",
                "message": null,
                "comments": [{ "path": "b.rs", "text": "Why?",
                    "lines": { "side": "new", "start": 3, "end": 5 } }],
                "repos": [{ "repo": "web", "base": "last_review" },
                    { "repo": "api", "base": "rewritten" }],
                "diff": "# repository: web\ndiff --git a/b.rs b/b.rs\n@@ -1 +1 @@\n-x\n+y\n\
                    # repository: api\ndiff --git a/c.rs b/c.rs\n@@ -1 +1 @@\n-x\n+y\n",
            }
        }))
        .unwrap();
        assert_eq!(code.hand_edits[0].files[0].change, FileChange::Renamed);
        let last = code.last_review.unwrap();
        assert_eq!(last.repos[1].base, ReviewBase::Rewritten);
        let repos: Vec<&str> = last.diff.files.iter().map(|f| f.repo.as_str()).collect();
        assert_eq!(repos, ["web", "api"]);
        assert_eq!(last.diff.files[0].lines.len(), 3);
        // A run without a review yet.
        let none: ReviewCode = serde_json::from_value(json!({ "last_review": null })).unwrap();
        assert_eq!(none, ReviewCode::default());
    }

    #[test]
    fn an_older_service_still_says_that_the_edits_are_put_aside() {
        let answer = |puts_aside: bool, leaves: Option<serde_json::Value>| {
            let mut answer = json!({
                "puts_aside": puts_aside,
                "hand_edits": [{ "repo": "web", "files": [] }],
            });
            if let Some(leaves) = leaves {
                answer["leaves_code"] = leaves;
            }
            read(&answer.to_string()).unwrap()
        };
        let older = answer(true, None);
        assert_eq!(older.leaves_code, older.hand_edits);
        assert!(answer(false, None).leaves_code.is_empty());
        // Said empty: nothing leaves.
        assert!(answer(true, Some(json!([]))).leaves_code.is_empty());
    }

    #[test]
    fn only_what_was_written_goes_with_an_answer() {
        let body = json!({ "kind": "approve" });
        assert_eq!(ReviewWords::default().join(body.clone()), body);
        let words = ReviewWords {
            seen: Some("abc".into()),
            message: None,
            comments: vec![ReviewNote {
                path: "a.rs".into(),
                lines: Some(NoteLines {
                    side: NoteSide::Old,
                    start: 2,
                    end: 4,
                }),
                code: String::new(),
                text: "Keep".into(),
            }],
        };
        assert_eq!(
            words.join(body),
            json!({
                "kind": "approve",
                "seen": "abc",
                "comments": [{ "path": "a.rs", "text": "Keep",
                    "lines": { "side": "old", "start": 2, "end": 4 } }],
            })
        );
    }
}
