//! Closing a task (spec §8): only once its executions are finished; frees worktrees,
//! checkpoint refs, merged `hp/` branches and session directories, keeps unmerged or
//! uncommitted work. Real temporary git repositories, fake harness only.

use std::path::Path;
use std::process::Command;

use crate::common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn branch_exists(repo: &Path, branch: &str) -> bool {
    !git_out(repo, &["branch", "--list", branch])
        .trim()
        .is_empty()
}

fn task_ids(tasks: &Value) -> Vec<&str> {
    tasks
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect()
}

fn kanban_ids(kanban: &Value) -> Vec<&str> {
    kanban["columns"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c["tasks"].as_array().unwrap())
        .map(|t| t["id"].as_str().unwrap())
        .collect()
}

/// Line of the close report for `kind` (and `execution`).
fn line<'a>(report: &'a Value, kind: &str, execution: &str) -> &'a Value {
    report["resources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["kind"] == kind && l["execution"] == execution)
        .unwrap_or_else(|| panic!("no {kind} line for {execution}: {report}"))
}

/// Runs the fake flow up to its review gate; returns (execution, request).
async fn run_to_gate(service: &Running, task: &str) -> (String, String) {
    let execution = service.run(task).await;
    let item = service.wait_for_inbox().await;
    (execution, item["request"].as_str().unwrap().to_owned())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_closes_in_any_state_when_the_human_says_so() {
    let env = Env::new();
    let service = env.start();
    // Never started: nothing to stop.
    let idle = service.new_task("Never started").await;
    let closed = service
        .post(&format!("/tasks/{idle}/close"), json!({}))
        .await;
    assert!(closed["task"]["closed_at"].is_string(), "{closed}");

    // It waits for a review: the run ends, and nothing asks any more.
    let task = service.new_task("Waits").await;
    let (execution, _) = run_to_gate(&service, &task).await;
    let closed = service
        .post(&format!("/tasks/{task}/close?stop=true"), json!({}))
        .await;
    assert!(closed["task"]["closed_at"].is_string(), "{closed}");
    service.wait_for_status(&execution, "cancelled").await;
    let inbox = service.get("/inbox").await;
    assert!(!inbox.to_string().contains(&task), "{inbox}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_frees_the_resources_of_merged_work() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Close me").await;
    let (execution, request) = run_to_gate(&service, &task).await;
    let worktree = env.worktree_of(&execution);
    let branch = env.branch_of(&execution);
    assert!(worktree.is_dir());
    assert!(branch_exists(&env.repo, &branch));

    // A live execution forbids closing.
    let close = format!("/projects/{PROJECT}/tasks/{task}/close");
    let (status, error) = service.call(Method::POST, &close, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "execution_active");

    service
        .post(
            &format!("/inbox/{request}/answer"),
            json!({ "kind": "approve" }),
        )
        .await;
    service.wait_for_status(&execution, "succeeded").await;

    // A checkpoint ref and a session directory left behind.
    git(
        &env.repo,
        &[
            "update-ref",
            &format!("refs/honeypot/{execution}/manual"),
            "HEAD",
        ],
    );
    let sessions = env
        .folder_of(&execution)
        .run_sessions(&execution.as_str().into());
    std::fs::create_dir_all(sessions.join("agent")).unwrap();

    let report = service.post(&close, json!({})).await;
    assert!(report["task"]["closed_at"].is_string(), "{report}");
    for kind in ["worktree", "checkpoint_refs", "branch", "session_dir"] {
        assert_eq!(
            line(&report, kind, &execution)["outcome"],
            "freed",
            "{report}"
        );
    }
    assert!(!worktree.exists());
    assert!(!branch_exists(&env.repo, &branch));
    assert!(!git_out(&env.repo, &["worktree", "list"]).contains("run-"));
    assert!(git_out(&env.repo, &["for-each-ref", "refs/honeypot/"]).is_empty());
    assert!(!sessions.exists());
    // What the changes are compared with is gone: said as such, not as a failure.
    let (status, error) = service
        .call(Method::GET, &format!("/executions/{execution}/diff"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "diff_gone");
    // History stays: the execution and its artifacts.
    service.get(&format!("/executions/{execution}")).await;
    let artifacts = service
        .get(&format!("/executions/{execution}/artifacts"))
        .await;
    assert!(!artifacts.as_array().unwrap().is_empty());

    // Out of the kanban and the default list; visible with the filter.
    let kanban = service.get(&format!("/projects/{PROJECT}/kanban")).await;
    assert!(!kanban_ids(&kanban).contains(&task.as_str()));
    assert!(kanban.get("closed").is_none());
    let kanban = service.get("/kanban?include_closed=true").await;
    assert!(!kanban_ids(&kanban).contains(&task.as_str()));
    assert_eq!(task_ids(&kanban["closed"]), vec![task.as_str()]);
    let tasks = service.get(&format!("/projects/{PROJECT}/tasks")).await;
    assert!(task_ids(&tasks).is_empty());
    let tasks = service
        .get(&format!("/projects/{PROJECT}/tasks?include_closed=true"))
        .await;
    assert_eq!(task_ids(&tasks), vec![task.as_str()]);

    // Closing again only retries the freeing: nothing is left.
    let again = service.post(&close, json!({})).await;
    assert!(again["resources"].as_array().unwrap().is_empty(), "{again}");

    // A refused launch leaves the task closed.
    let (status, _) = service
        .call(
            Method::POST,
            &format!("/projects/{PROJECT}/tasks/{task}/executions"),
            Some(json!({ "orchestration": "missing" })),
        )
        .await;
    assert!(!status.is_success());
    assert!(service.get(&format!("/tasks/{task}")).await["closed_at"].is_string());
    // Launch directly, without a separate reopen command.
    service.run(&task).await;
    assert!(service.get(&format!("/tasks/{task}")).await["closed_at"].is_null());
    let kanban = service.get(&format!("/projects/{PROJECT}/kanban")).await;
    assert!(kanban_ids(&kanban).contains(&task.as_str()));
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closing_keeps_unmerged_and_uncommitted_work() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Keep my work").await;

    // First execution: a commit on its branch, not merged anywhere.
    let (first, _) = run_to_gate(&service, &task).await;
    let first_dir = env.worktree_of(&first);
    std::fs::write(first_dir.join("feature.txt"), "work\n").unwrap();
    git(&first_dir, &["add", "-A"]);
    git(&first_dir, &["commit", "-q", "-m", "feature"]);
    service
        .post(&format!("/executions/{first}/cancel"), json!({}))
        .await;
    service.wait_for_status(&first, "cancelled").await;

    // Second execution: uncommitted changes in its worktree.
    let (second, _) = run_to_gate(&service, &task).await;
    let second_dir = env.worktree_of(&second);
    std::fs::write(second_dir.join("draft.txt"), "draft\n").unwrap();
    service
        .post(&format!("/executions/{second}/cancel"), json!({}))
        .await;
    service.wait_for_status(&second, "cancelled").await;

    let report = service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/close"),
            json!({}),
        )
        .await;

    // Clean worktree removed, unmerged branch kept.
    assert_eq!(line(&report, "worktree", &first)["outcome"], "freed");
    let kept = line(&report, "branch", &first);
    assert_eq!(kept["outcome"], "kept", "{report}");
    assert_eq!(kept["reason"], "unmerged");
    assert!(!first_dir.exists());
    assert!(branch_exists(&env.repo, &env.branch_of(&first)));

    // Dirty worktree kept, and its branch with it.
    let kept = line(&report, "worktree", &second);
    assert_eq!(kept["outcome"], "kept", "{report}");
    assert_eq!(kept["reason"], "uncommitted_changes");
    assert_eq!(line(&report, "branch", &second)["reason"], "worktree_kept");
    assert!(second_dir.join("draft.txt").exists());
    assert!(branch_exists(&env.repo, &env.branch_of(&second)));

    // Once merged into the base branch, closing again frees the first branch.
    git(
        &env.repo,
        &["merge", "-q", "--ff-only", &env.branch_of(&first)],
    );
    let report = service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/close"),
            json!({}),
        )
        .await;
    assert_eq!(
        line(&report, "branch", &first)["outcome"],
        "freed",
        "{report}"
    );
    assert!(!branch_exists(&env.repo, &env.branch_of(&first)));
    service.shutdown();
}

/// A recipe with a second gate after its first review.
const TWO_GATES: &str = r#"
name: two-gates
steps:
  - id: spec
    type: agent
    agent: fake-analyst
    input: task.md
    output: plan.md
  - { id: first-review, type: human_gate, kind: review, show: plan.md }
  - { id: last-review, type: human_gate, kind: review, show: plan.md }
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_last_review_is_approved_and_the_task_closed_in_one_call() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Good as it is").await;
    let (execution, request) = run_to_gate(&service, &task).await;
    let item = service.wait_for_inbox().await;
    assert_eq!(item["last_step"], true, "{item}");
    std::fs::write(env.worktree_of(&execution).join("draft.txt"), "draft\n").unwrap();

    // The file written by hand is seen first.
    let review = service
        .get(&format!("/executions/{execution}/review"))
        .await;
    let body = json!({ "request": request, "seen": review["revision"] });
    let at = format!("/tasks/{task}/approve-and-close");
    let report = service.post(&at, body).await;
    assert!(report["task"]["closed_at"].is_string(), "{report}");
    let run = service.get(&format!("/executions/{execution}")).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    // Work nobody committed is kept, as with a plain close.
    assert_eq!(
        line(&report, "worktree", &execution)["reason"],
        "uncommitted_changes"
    );
    assert!(env.worktree_of(&execution).join("draft.txt").exists());

    // Sent again: the review is answered, the task stays closed.
    let again = service.post(&at, json!({ "request": request })).await;
    assert!(again["task"]["closed_at"].is_string(), "{again}");
    service.shutdown();
}

/// Several runs of a task wait for their last review: closing the task once answers them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn approving_one_review_closes_a_task_where_several_wait() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Two agents").await;
    let first = service.run(&task).await;
    let second = service.run(&task).await;
    let asked = wait_for("both reviews", || async {
        let inbox = service.get("/inbox").await;
        let items = inbox["items"].as_array()?.clone();
        (items.len() == 2).then_some(items)
    })
    .await;
    assert!(asked.iter().all(|item| item["last_step"] == true));

    let body = json!({ "request": asked[0]["request"] });
    let at = format!("/tasks/{task}/approve-and-close");
    let report = service.post(&at, body).await;
    assert!(report["task"]["closed_at"].is_string(), "{report}");
    for execution in [first, second] {
        let run = service.get(&format!("/executions/{execution}")).await;
        assert_eq!(run["status"], "succeeded", "{run}");
    }
    let inbox = service.get("/inbox").await;
    assert_eq!(inbox["items"].as_array().map(Vec::len), Some(0), "{inbox}");
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_with_steps_left_after_it_does_not_close_the_task() {
    let env = Env::new();
    std::fs::write(env.root.join("orchestrations/two-gates.yaml"), TWO_GATES).unwrap();
    let service = env.start();
    let task = service.new_task("Two reviews").await;
    service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/executions"),
            json!({ "orchestration": "two-gates", "mode": "worktree" }),
        )
        .await;
    let item = service.wait_for_inbox().await;
    assert_eq!(item["last_step"], false, "{item}");

    let (status, error) = service
        .call(
            Method::POST,
            &format!("/tasks/{task}/approve-and-close"),
            Some(json!({ "request": item["request"] })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "steps_left");
    // Nothing was approved.
    let still = service.wait_for_inbox().await;
    assert_eq!(still["request"], item["request"]);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_put_aside_comes_back_when_the_human_answers() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Not now").await;
    let (execution, request) = run_to_gate(&service, &task).await;

    let at = format!("/tasks/{task}");
    let snoozed = service.post(&format!("{at}/snooze"), json!({})).await;
    assert!(snoozed["snoozed_at"].is_string(), "{snoozed}");
    let back = service.post(&format!("{at}/unsnooze"), json!({})).await;
    assert!(back["snoozed_at"].is_null(), "{back}");

    let timed = service
        .post(&format!("{at}/snooze"), json!({ "hours": 4 }))
        .await;
    let read = |key: &str| timed[key].as_str().unwrap().parse::<jiff::Timestamp>();
    let hours = read("snoozed_until").unwrap() - read("snoozed_at").unwrap();
    assert!((hours.as_secs() - 4 * 3600).abs() < 60);
    let none = Some(json!({ "hours": 0 }));
    let (refused, _) = service
        .call(Method::POST, &format!("{at}/snooze"), none)
        .await;
    assert!(refused.is_client_error());
    let pinned = service.post(&format!("{at}/pin"), json!({})).await;
    assert!(pinned["pinned_at"].is_string(), "{pinned}");
    let (status, answer) = service
        .call(
            Method::POST,
            &format!("/inbox/{request}/answer"),
            Some(json!({ "kind": "approve" })),
        )
        .await;
    assert!(status.is_success(), "{answer}");
    let now = service.get(&at).await;
    assert!(now["snoozed_at"].is_null() && now["snoozed_until"].is_null());
    assert!(now["pinned_at"].is_string());
    let unpinned = service.post(&format!("{at}/unpin"), json!({})).await;
    assert!(unpinned["pinned_at"].is_null());
    service.wait_for_status(&execution, "succeeded").await;

    service.post(&format!("{at}/close"), json!({})).await;
    let snoozed = service.post(&format!("{at}/snooze"), json!({})).await;
    assert!(snoozed["closed_at"].is_null());
    assert!(snoozed["snoozed_at"].is_string());
    service.shutdown();
}
