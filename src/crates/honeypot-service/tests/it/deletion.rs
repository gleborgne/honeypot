//! Tasks seen without a project, their linked projects, and their complete deletion.
//! Real temporary git repositories, fake harness only.

use std::path::Path;
use std::process::Command;

use crate::common::*;
use reqwest::{Method, StatusCode};
use serde_json::json;

fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_that_never_ran_goes_at_once() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Never ran").await;
    let folder = env.task_folder(&task);
    let usage = format!("/tasks/{task}/disk-usage");
    let before = service.get(&usage).await.as_u64().unwrap();
    let sub = folder.dir().join("nested");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("sample"), b"12345").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(folder.dir(), sub.join("loop")).unwrap();
    assert_eq!(service.get(&usage).await, before + 5);
    let preview = service.get(&format!("/tasks/{task}/deletion")).await;
    assert_eq!(preview["needs_confirmation"], false, "{preview}");

    let path = format!("/projects/{PROJECT}/tasks/{task}");
    let (status, report) = service.call(Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert!(report["leftover"].is_null());
    assert!(!folder.dir().exists());
    let (status, _) = service
        .call(Method::GET, &format!("/tasks/{task}"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_shows_the_work_then_destroys_everything() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Delete me").await;
    let kept = service.new_task("Keep me").await;
    let before = service.get(&format!("/tasks/{task}/deletion")).await;
    let execution = service.run(&task).await;
    service.wait_for_inbox().await;
    // A launch alone invalidates a previously safe confirmation.
    let token = before["token"].as_str().unwrap();
    let (status, _) = service
        .call(
            Method::DELETE,
            &format!("/tasks/{task}?confirm={token}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let folder = env.task_folder(&task);
    let worktree = env.worktree_of(&execution);
    let branch = env.branch_of(&execution);
    std::fs::write(worktree.join("feature.txt"), "work\n").unwrap();
    git(&worktree, &["add", "-A"]);
    git(&worktree, &["commit", "-q", "-m", "feature"]);

    // Running, with a commit nobody else has: refused, and nothing changed.
    let path = format!("/tasks/{task}");
    let (status, error) = service.call(Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "deletion_unconfirmed");
    let preview = &error["error"]["preview"];
    assert_eq!(preview["running"][0]["id"], execution.as_str());
    assert_eq!(preview["at_risk"][0]["kind"], "unmerged_commits");
    assert_eq!(preview["at_risk"][0]["count"], 1);
    let old = preview["token"].as_str().unwrap().to_owned();
    let view = service.get(&format!("/executions/{execution}")).await;
    assert_eq!(view["status"], "waiting_review");

    // New work since the preview: that confirmation no longer covers it.
    std::fs::write(worktree.join("draft.txt"), "draft\n").unwrap();
    let (status, error) = service
        .call(Method::DELETE, &format!("{path}?confirm={old}"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    let token = error["error"]["preview"]["token"].as_str().unwrap();
    assert_ne!(token, old);

    let (status, report) = service
        .call(Method::DELETE, &format!("{path}?confirm={token}"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert!(report["leftover"].is_null(), "{report}");
    assert!(!folder.dir().exists());
    assert!(git_out(&env.repo, &["branch", "--list", &branch]).is_empty());
    assert!(git_out(&env.repo, &["for-each-ref", "refs/honeypot/"]).is_empty());
    assert_eq!(git_out(&env.repo, &["worktree", "list"]).lines().count(), 1);
    assert!(env.repo.join("README.md").is_file());

    // Nothing of it anywhere, the other task is untouched, and it stays so.
    for round in 0..2 {
        let tasks = service.get("/tasks?include_closed=true").await;
        assert_eq!(tasks.as_array().unwrap().len(), 1, "round {round}");
        assert_eq!(tasks[0]["id"], kept.as_str());
        let inbox = service.get("/inbox").await;
        assert!(inbox["items"].as_array().unwrap().is_empty());
    }
    let (status, _) = service
        .call(Method::GET, &format!("/executions/{execution}"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_worktrees_agents_asked_for_go_with_the_task() {
    use honeypot_core::{ExecutionEvent, WorktreeRepo};
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Two copies").await;
    let execution = service.run(&task).await;
    service.wait_for_inbox().await;
    let folder = env.task_folder(&task);
    let main = env.branch_of(&execution);
    service.crash();

    // What an agent leaves behind with `create_worktree`, and one commit of its own.
    let branch = main.replace(main.rsplit('/').next().unwrap(), "api");
    let copy = folder.worktree("api").join("app");
    let path = copy.display().to_string();
    git(&env.repo, &["worktree", "add", "-q", "-b", &branch, &path]);
    std::fs::write(copy.join("api.txt"), "work\n").unwrap();
    git(&copy, &["add", "-A"]);
    git(&copy, &["commit", "-q", "-m", "api"]);
    honeypot_store::EventLog::<ExecutionEvent>::open(folder.run_events(&execution.as_str().into()))
        .unwrap()
        .0
        .append(ExecutionEvent::WorktreeCreated {
            name: "api".into(),
            agent: None,
            repos: vec![WorktreeRepo {
                name: "app".into(),
                branch: branch.clone(),
                workdir: copy.clone(),
                base: git_out(&env.repo, &["rev-parse", "HEAD"]).trim().into(),
            }],
        })
        .unwrap();

    let service = env.start();
    let view = service.get(&format!("/executions/{execution}")).await;
    assert_eq!(view["worktrees"][0]["name"], "api", "{view}");
    let preview = service.get(&format!("/tasks/{task}/deletion")).await;
    let at_risk = preview["at_risk"].as_array().unwrap();
    assert_eq!(at_risk.len(), 1, "{preview}");
    assert_eq!(at_risk[0]["kind"], "unmerged_commits");
    let token = preview["token"].as_str().unwrap();
    let (status, report) = service
        .call(
            Method::DELETE,
            &format!("/tasks/{task}?confirm={token}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert!(report["leftover"].is_null(), "{report}");
    assert!(!folder.dir().exists());
    assert!(git_out(&env.repo, &["branch", "--list", "hp/*"]).is_empty());
    assert_eq!(git_out(&env.repo, &["worktree", "list"]).lines().count(), 1);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deletion_cut_by_a_crash_is_finished_at_the_next_start() {
    use honeypot_core::TaskEvent;
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Half deleted").await;
    service.run(&task).await;
    service.wait_for_inbox().await;
    let folder = env.task_folder(&task);
    service.crash();
    honeypot_store::EventLog::<TaskEvent>::open(folder.events())
        .unwrap()
        .0
        .append(TaskEvent::TaskDeleting)
        .unwrap();

    let service = env.start();
    let tasks = service.get("/tasks").await;
    assert!(tasks.as_array().unwrap().is_empty(), "{tasks}");
    wait_for("the folder to go", || async {
        (!folder.dir().exists()).then_some(())
    })
    .await;
    assert_eq!(git_out(&env.repo, &["worktree", "list"]).lines().count(), 1);
    assert!(git_out(&env.repo, &["branch", "--list", "hp/*"]).is_empty());
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn linked_projects_are_the_scope_of_the_runs() {
    let env = Env::new();
    // A second project whose repository has the same name.
    let other = env.tmp.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    std::fs::write(other.join("README.md"), "other\n").unwrap();
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", "initial"]);
    let dir = env.root.join("projects").join("second");
    std::fs::create_dir_all(&dir).unwrap();
    let path = other.display().to_string().replace('\\', "/");
    std::fs::write(
        dir.join("project.yaml"),
        format!("name: Second\nrepos:\n  - name: app\n    path: '{path}'\n"),
    )
    .unwrap();

    let service = env.start();
    let created = service.post("/tasks", json!({ "title": "Idea" })).await;
    assert!(created["project"].is_null(), "{created}");
    let task = created["id"].as_str().unwrap().to_owned();
    let link = format!("/tasks/{task}/projects");
    let body = json!({ "projects": [PROJECT, "second"] });
    let (status, error) = service.call(Method::PUT, &link, Some(body.clone())).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
    for id in [PROJECT, "second"] {
        service.post("/projects", json!({ "id": id })).await;
    }
    let (status, view) = service.call(Method::PUT, &link, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["project"], PROJECT);
    assert_eq!(view["projects"], json!([PROJECT, "second"]));

    // One task: in the lists of both projects, once in the global one.
    for id in [PROJECT, "second"] {
        let tasks = service.get(&format!("/projects/{id}/tasks")).await;
        assert_eq!(tasks.as_array().unwrap().len(), 1);
    }
    let kanban = service.get("/kanban").await;
    assert_eq!(kanban["columns"][0]["tasks"].as_array().unwrap().len(), 1);

    let execution = service.run(&task).await;
    let worktree = env.worktree_of(&execution);
    assert!(worktree.join("README.md").is_file());
    let second = worktree.with_file_name("second-app");
    assert_eq!(
        std::fs::read_to_string(second.join("README.md"))
            .unwrap()
            .trim(),
        "other"
    );
    service.shutdown();
}
