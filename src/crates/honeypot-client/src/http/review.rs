//! The review of a task over HTTP: put together from several calls, or read again as one.

use honeypot_core::TaskId;
use jiff::Timestamp;

use super::*;
use crate::api;

/// How many times the changes are read again when the code moved meanwhile.
const SAME_CODE_TRIES: usize = 3;

impl HttpClient {
    /// All of a review except its code and its changes, left empty.
    pub(super) fn review_apart_from_its_code(&self, task: &TaskId) -> ClientResult<ReviewView> {
        let detail = self.task_detail(task)?;
        let id = detail
            .latest_execution
            .clone()
            .ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        let exec = self.api_execution(&id)?;
        let defs = self.definitions(&detail.project);
        let view = api::execution_view(&exec, defs.get(&exec.orchestration), Timestamp::now());
        let pending = exec.pending.iter().find(|p| p.kind == "review");
        let step = pending.map(|p| p.step.clone()).unwrap_or_else(|| {
            view.steps[view.current_step.min(view.steps.len().saturating_sub(1))]
                .id
                .clone()
        });
        let step_index = view.steps.iter().position(|s| s.id == step).unwrap_or(0);
        let written = self.artifact(&id, "summary.md").ok();
        let summary_md = api::with_missing(
            written
                .or_else(|| pending.and_then(|p| p.prompt.clone()))
                .unwrap_or_default(),
            pending.map_or(&[], |p| p.missing.as_slice()),
        );
        // The reviewer's verdict, when an agent submitted one.
        let verdict = api::verdict_artifact(&exec.artifacts)
            .and_then(|name| self.artifact(&id, &name).ok())
            .and_then(|json| api::parse_verdict(&json));
        let verdict = api::current_verdict(verdict, pending);
        let criteria = match &verdict {
            Some(v) if !v.criteria.is_empty() => v.criteria.clone(),
            _ => detail
                .success_criteria
                .iter()
                .map(|text| CriterionView {
                    text: text.clone(),
                    proof: Proof::ToVerify,
                    checked: false,
                    comment: None,
                })
                .collect(),
        };
        let worktrees = exec
            .workspace
            .iter()
            .flat_map(|w| &w.repos)
            .filter(|r| !r.workdir.is_empty())
            .map(|r| Worktree {
                repo: r.name.clone(),
                branch: r.branch.clone(),
                path: r.workdir.clone(),
            })
            .collect();
        Ok(ReviewView {
            code: ReviewCode::default(),
            task: task.clone(),
            execution: id.clone(),
            project: detail.project.clone(),
            title: detail.title.clone(),
            step,
            step_index,
            steps_total: view.steps.len(),
            summary_md,
            verdict,
            criteria,
            worktrees,
            rollback: view.checkpoints.last().cloned(),
            diff: DiffData::default(),
        })
    }

    /// The review as it is now. The revision it gives is always the one of the changes it gives:
    /// it fails when one of the two cannot be read, or when the code moves all the while.
    pub(crate) fn review_as_one(&self, task: &TaskId) -> ClientResult<ReviewView> {
        let review = self.review_apart_from_its_code(task)?;
        let mut code = self.review_code(&review.execution)?;
        for _ in 0..SAME_CODE_TRIES {
            let diff = self.diff(&review.execution)?;
            let after = self.review_code(&review.execution)?;
            if after.is_same(&code) {
                return Ok(ReviewView {
                    code: after,
                    diff,
                    ..review
                });
            }
            code = after;
        }
        Err(ClientError::Api {
            code: "code_changed".into(),
            message: "the code keeps changing while it is read".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use super::*;

    /// A service whose code goes through these revisions, one at each question about it.
    fn service(mut revisions: Vec<&'static str>, diff: &'static str) -> HttpClient {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let head: Vec<String> = (lines.map_while(Result::ok))
                    .take_while(|line| !line.is_empty())
                    .collect();
                let path = head[0].split(' ').nth(1).unwrap_or_default();
                let path = path.split('?').next().unwrap_or_default();
                let (status, body) = match path.rsplit('/').next().unwrap_or_default() {
                    "t1" => ("200 OK", TASK.to_owned()),
                    "e1" => ("200 OK", RUN.to_owned()),
                    "review" => {
                        let now = revisions[0];
                        if revisions.len() > 1 {
                            revisions.remove(0);
                        }
                        let body = format!(r#"{{"request":"r1","revision":"{now}"}}"#);
                        ("200 OK", body)
                    }
                    "diff" if diff.is_empty() => ("503 Service Unavailable", String::new()),
                    "diff" => ("200 OK", diff.to_owned()),
                    _ => ("404 Not Found", String::new()),
                };
                let length = body.len();
                let head = format!("HTTP/1.1 {status}\r\nconnection: close");
                let _ = write!(stream, "{head}\r\ncontent-length: {length}\r\n\r\n{body}");
            }
        });
        HttpClient::new(ServiceAddress {
            base_url: format!("http://127.0.0.1:{port}"),
            token: Some("t".into()),
            token_file: None,
        })
    }

    const TASK: &str = r#"{"id":"t1","title":"Menu","latest_execution":"e1"}"#;
    const RUN: &str = r#"{"id":"e1","task":"t1","status":"waiting_review","pending":[
        {"request":"r1","step":"human","kind":"review","requested_at":"2026-12-25T10:00:00Z"}]}"#;
    const DIFF: &str = "diff --git a/a.rs b/a.rs\n@@ -1 +1 @@\n-x\n+y\n";

    #[test]
    fn a_revision_never_comes_without_its_changes() {
        let task = TaskId::from("t1");
        let read = |revisions: &[&'static str], diff| {
            let review = service(revisions.to_vec(), diff).review_now(&task);
            review.map(|review| (review.code.revision.unwrap(), review.diff.files.len()))
        };
        assert_eq!(read(&["a"], DIFF), Ok(("a".into(), 1)));
        // The code moved while the changes were read: they are read again.
        assert_eq!(read(&["a", "b"], DIFF), Ok(("b".into(), 1)));
        let moving = read(&["a", "b", "c", "d"], DIFF);
        assert!(matches!(moving, Err(ClientError::Api { code, .. }) if code == "code_changed"));
        // The changes cannot be read: this is not a review without any.
        assert!(read(&["a"], "").is_err());
        // The screen that shows what it can still opens.
        let shown = service(vec!["a"], "").review(&task).unwrap();
        assert!(shown.diff.files.is_empty());
        assert_eq!(shown.code.revision, None);
    }
}
