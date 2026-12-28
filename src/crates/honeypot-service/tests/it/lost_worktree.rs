//! A review whose worktree is gone: its changes are read in the Git history, or refused.

use std::path::PathBuf;

use crate::common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// The run writes a file, and nobody commits it before the review.
pub const FLOW: &str = r#"
name: fake-flow
steps:
  - { id: spec, type: agent, agent: fake-analyst, input: task.md, output: plan.md }
  - { id: edit, type: action, action: run_command, command: "echo from-the-run>> touched.txt" }
  - id: plan-review
    type: human_gate
    kind: review
    show: plan.md
    on_reject: { goto: edit }
"#;

struct Lab {
    env: Env,
    service: Running,
    execution: String,
    task: String,
    request: String,
}

impl Lab {
    async fn new(mode: &str) -> Self {
        Self::with(mode, FLOW).await
    }

    async fn with(mode: &str, flow: &str) -> Self {
        let env = Env::new();
        std::fs::write(env.root.join("orchestrations/fake-flow.yaml"), flow).unwrap();
        let service = env.start();
        let task = service.new_task("Look at me").await;
        let run = service
            .post(
                &format!("/projects/{PROJECT}/tasks/{task}/executions"),
                json!({ "orchestration": ORCHESTRATION, "mode": mode }),
            )
            .await;
        let request = service.wait_for_inbox().await["request"].clone();
        Self {
            env,
            service,
            execution: run["id"].as_str().unwrap().to_owned(),
            task,
            request: request.as_str().unwrap().to_owned(),
        }
    }

    fn dir(&self) -> PathBuf {
        self.env.worktree_of(&self.execution)
    }

    /// What Windows leaves when a program still uses the folder.
    fn empty_folder(&self) {
        std::fs::remove_dir_all(self.dir()).unwrap();
        std::fs::create_dir(self.dir()).unwrap();
    }

    /// The folder of the project shows something else than the work of the run.
    fn open_another_branch(&self) {
        let repo = &self.env.repo;
        git(repo, &["checkout", "-q", "-b", "elsewhere"]);
        std::fs::write(repo.join("committed.txt"), "not-the-run\n").unwrap();
        git(repo, &["add", "-A"]);
        git(repo, &["commit", "-q", "-m", "something else"]);
        std::fs::write(repo.join("draft.txt"), "not-the-run\n").unwrap();
    }

    /// Nothing is left of the work in Git.
    fn forget_everything(&self) {
        let repo = &self.env.repo;
        for name in refs(&self.env, &self.execution) {
            if name.contains("gate") {
                git(repo, &["update-ref", "-d", &name]);
            }
        }
        git(repo, &["worktree", "prune"]);
        git(
            repo,
            &["branch", "-D", &self.env.branch_of(&self.execution)],
        );
    }

    async fn read(&self, what: &str) -> (StatusCode, Value) {
        let path = format!("/executions/{}/{what}", self.execution);
        self.service.call(Method::GET, &path, None).await
    }

    async fn see(&self, what: &str) -> Value {
        let (status, value) = self.read(what).await;
        assert_eq!(status, StatusCode::OK, "{what}: {value}");
        value
    }

    async fn answer(&self, body: Value) -> (StatusCode, Value) {
        let path = format!("/inbox/{}/answer", self.request);
        self.service.call(Method::POST, &path, Some(body)).await
    }

    async fn close(&self, seen: &Value) -> Value {
        let path = format!("/tasks/{}/approve-and-close", self.task);
        let body = json!({ "request": self.request, "seen": seen });
        self.service.post(&path, body).await
    }
}

/// The hidden refs of a run.
pub fn refs(env: &Env, execution: &str) -> Vec<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(&env.repo)
        .args(["for-each-ref", "--format=%(refname)"])
        .arg(format!("refs/honeypot/{execution}/"))
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    text.lines().map(str::to_owned).collect()
}

fn code(answer: &(StatusCode, Value)) -> (u16, &str) {
    let code = answer.1["error"]["code"].as_str().unwrap_or_default();
    (answer.0.as_u16(), code)
}

fn is_of_the_run(diff: &Value) {
    let diff = diff.as_str().unwrap();
    assert!(diff.contains("+from-the-run"), "{diff}");
    assert!(!diff.contains("not-the-run"), "{diff}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_emptied_folder_is_reviewed_approved_and_closed_from_the_history() {
    let lab = Lab::new("worktree").await;
    let before = lab.see("review").await;
    let shown = lab.see("diff").await;
    lab.empty_folder();
    lab.open_another_branch();

    let review = lab.see("review").await;
    assert_eq!(review["revision"], before["revision"], "{review}");
    assert_eq!(review["hand_edits"], json!([]), "{review}");
    let diff = lab.see("diff").await;
    is_of_the_run(&diff);
    assert_eq!(diff, shown);
    let guide = lab.see("review/guide").await.to_string();
    assert!(guide.contains("touched.txt"), "{guide}");
    assert!(!guide.contains("draft.txt"), "{guide}");

    let report = lab.close(&review["revision"]).await;
    assert!(report["task"]["closed_at"].is_string(), "{report}");
    lab.service
        .wait_for_status(&lab.execution, "succeeded")
        .await;
    // Nobody committed the work: its last copy is kept, and the report names it.
    let lines = report["resources"].as_array().unwrap();
    let kept = lines.iter().find(|line| line["kind"] == "checkpoint_refs");
    let kept = kept.expect("the snapshots");
    assert_eq!(kept["outcome"], "kept", "{report}");
    assert_eq!(kept["reason"], "uncommitted_changes", "{report}");
    let left = refs(&lab.env, &lab.execution);
    assert_eq!(json!(left), json!([kept["target"]]), "{report}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_folder_never_shows_the_one_of_the_project() {
    let lab = Lab::new("worktree").await;
    std::fs::remove_dir_all(lab.dir()).unwrap();
    lab.open_another_branch();

    is_of_the_run(&lab.see("diff").await);
    let review = lab.see("review").await;
    assert_eq!(review["hand_edits"], json!([]), "{review}");
    let (status, error) = lab
        .answer(json!({ "kind": "approve", "seen": review["revision"] }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    lab.service
        .wait_for_status(&lab.execution, "succeeded")
        .await;
    is_of_the_run(&lab.see("diff").await);
}

/// What an agent does that commits its work, then removes its worktree.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn commits_made_before_the_folder_went_are_seen_first() {
    let lab = Lab::new("worktree").await;
    let before = lab.see("review").await;
    std::fs::write(lab.dir().join("more.txt"), "later-in-the-run\n").unwrap();
    git(&lab.dir(), &["add", "-A"]);
    git(&lab.dir(), &["commit", "-q", "-m", "all of it"]);
    let dir = lab.dir().display().to_string();
    git(&lab.env.repo, &["worktree", "remove", "--force", &dir]);
    lab.open_another_branch();

    let diff = lab.see("diff").await;
    is_of_the_run(&diff);
    assert!(diff.as_str().unwrap().contains("+later-in-the-run"));
    let old = json!({ "kind": "approve", "seen": before["revision"] });
    assert_eq!(code(&lab.answer(old).await), (409, "code_changed"));
    let review = lab.see("review").await;
    let edits = &review["hand_edits"][0];
    assert_eq!(edits["files"][0]["path"], "more.txt", "{review}");
    assert_eq!(edits["commits"][0]["title"], "all of it", "{review}");

    // All of it is on the branch, which is kept: the snapshots can go.
    let report = lab.close(&review["revision"]).await;
    assert!(report["task"]["closed_at"].is_string(), "{report}");
    assert!(refs(&lab.env, &lab.execution).is_empty(), "{report}");
}

/// The agent commits its work and removes its own worktree, before the review even opens.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_removed_by_the_run_itself_is_reviewed_from_its_branch() {
    let flow = FLOW.replace(
        ">> touched.txt",
        ">> touched.txt && git add -A && git commit -q -m work \
         && git worktree remove --force . || echo in use",
    );
    let lab = Lab::with("worktree", &flow).await;
    assert!(!lab.dir().join("touched.txt").exists());
    lab.open_another_branch();
    is_of_the_run(&lab.see("diff").await);
    let review = lab.see("review").await;
    let report = lab.close(&review["revision"]).await;
    assert!(report["task"]["closed_at"].is_string(), "{report}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn corrections_bring_the_folder_back_with_its_work() {
    let lab = Lab::new("worktree").await;
    lab.empty_folder();
    lab.open_another_branch();
    let review = lab.see("review").await;
    let (status, error) = lab
        .answer(json!({
            "kind": "reject", "feedback": "Again.", "seen": review["revision"],
        }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    wait_for("the next review", || async {
        let inbox = lab.service.get("/inbox").await;
        let next = inbox["items"][0]["request"].as_str().map(str::to_owned);
        next.filter(|next| *next != lab.request)
    })
    .await;
    // The step ran again on the work of the first pass.
    let text = std::fs::read_to_string(lab.dir().join("touched.txt")).unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(!lab.dir().join("committed.txt").exists());
    let last = lab.see("review").await["last_review"].clone();
    assert_eq!(last["repos"][0]["base"], "last_review", "{last}");
    assert_eq!(last["diff"].as_str().unwrap().matches("\n+f").count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_that_is_nowhere_any_more_is_refused() {
    let lab = Lab::new("worktree").await;
    let review = lab.see("review").await;
    lab.empty_folder();
    lab.open_another_branch();
    lab.forget_everything();

    for what in ["diff", "review"] {
        assert_eq!(code(&lab.read(what).await), (409, "code_lost"), "{what}");
    }
    let approve = json!({ "kind": "approve", "seen": review["revision"] });
    assert_eq!(code(&lab.answer(approve).await), (409, "code_lost"));
    let still = lab.service.wait_for_inbox().await;
    assert_eq!(still["request"], lab.request.as_str(), "{still}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_the_current_branch_the_folder_of_the_project_is_read() {
    let lab = Lab::new("current_branch").await;
    is_of_the_run(&lab.see("diff").await);
    std::fs::write(lab.env.repo.join("mine.txt"), "by-hand\n").unwrap();
    let diff = lab.see("diff").await;
    assert!(diff.as_str().unwrap().contains("+by-hand"), "{diff}");
    let review = lab.see("review").await;
    assert_eq!(review["shared"], true, "{review}");
    assert_eq!(review["hand_edits"][0]["files"][0]["path"], "mine.txt");
    let (status, error) = lab
        .answer(json!({ "kind": "approve", "seen": review["revision"] }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    lab.service
        .wait_for_status(&lab.execution, "succeeded")
        .await;
}

/// The run is taken up again with the work it had, not with a bare branch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_keeps_the_work_of_a_missing_folder() {
    let mut lab = Lab::new("worktree").await;
    std::fs::remove_dir_all(lab.dir()).unwrap();
    lab.open_another_branch();
    lab.service.crash();
    lab.service = lab.env.start();
    lab.service
        .wait_for_status(&lab.execution, "waiting_review")
        .await;
    is_of_the_run(&lab.see("diff").await);
    let review = lab.see("review").await;
    assert_eq!(review["hand_edits"], json!([]), "{review}");
}
