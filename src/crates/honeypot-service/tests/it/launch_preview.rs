//! What a launch would do, said before it: the steps, everything that is missing, and the choice
//! to end at the last human review. The preview and the launch must always agree.

use std::sync::Arc;

use honeypot_service::ServiceConfig;
use honeypot_workspace::git_host::CliGitHost;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::{Env, PROJECT, Running, git, wait_for};

const GITHUB: &str = "https://github.com/acme/shop.git";

/// The review is in the recipe called; the steps that publish are in both.
const RELEASE: &str = "
name: release
steps:
  - { id: work, type: agent, agent: fake-analyst, input: task.md, output: plan.md }
  - { id: deliver, type: orchestration, use: deliver }
  - { id: pr, type: action, action: create_pr }
";

const DELIVER: &str = "
name: deliver
steps:
  - { id: look, type: human_gate, kind: review }
  - { id: push, type: action, action: git_push }
";

const NO_REVIEW: &str = "
name: no-review
steps:
  - { id: push, type: action, action: git_push }
";

/// A project of two repositories, without any remote, and no program to publish with.
fn env() -> Env {
    let env = Env::new();
    for (name, text) in [
        ("release", RELEASE),
        ("deliver", DELIVER),
        ("no-review", NO_REVIEW),
    ] {
        let file = env.root.join(format!("orchestrations/{name}.yaml"));
        std::fs::write(file, text).unwrap();
    }
    let docs = env.tmp.path().join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    git(&docs, &["init", "-q", "-b", "writing"]);
    std::fs::write(docs.join("README.md"), "docs\n").unwrap();
    git(&docs, &["add", "-A"]);
    git(&docs, &["commit", "-q", "-m", "initial"]);
    let slashes = |path: &std::path::Path| path.display().to_string().replace('\\', "/");
    std::fs::write(
        env.root.join(format!("projects/{PROJECT}/project.yaml")),
        format!(
            "name: Demo\nrepos:\n  - {{ name: app, path: '{}', setup: 'echo x > ran.txt' }}\n  - {{ name: docs, path: '{}' }}\n",
            slashes(&env.repo),
            slashes(&docs)
        ),
    )
    .unwrap();
    env
}

fn config(env: &Env) -> ServiceConfig {
    let mut config = env.config();
    config.git_host = Arc::new(CliGitHost::with_programs("no-such-gh", "no-such-az"));
    config
}

async fn preview(service: &Running, mut body: Value) -> Value {
    body["projects"] = json!([PROJECT]);
    service.post("/launch-preview", body).await
}

/// `[step, repo, missing]` of every problem.
fn problems(of: &Value) -> Vec<[String; 3]> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    of["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| [text(&p["step"]), text(&p["repo"]), text(&p["missing"])])
        .collect()
}

fn executions(task: &str) -> String {
    format!("/projects/{PROJECT}/tasks/{task}/executions")
}

#[tokio::test]
async fn the_preview_names_every_problem_and_starts_nothing() {
    let env = env();
    let service = Running::start(config(&env));
    let task = service.new_task("Ship it").await;

    let seen = preview(&service, json!({ "orchestration": "release" })).await;
    let commit = |dir: &std::path::Path| {
        let head = honeypot_git::Repo::open(dir).unwrap().head().unwrap();
        head.unwrap()[..8].to_owned()
    };
    let ids: Vec<&str> = seen["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["work", "deliver", "deliver.look", "deliver.push", "pr"]
    );
    let no_remote = |step: &str, repo: &str| [step, repo, "no_remote"].map(str::to_owned);
    let all = [
        no_remote("deliver.push", "app"),
        no_remote("deliver.push", "docs"),
        no_remote("pr", "app"),
        no_remote("pr", "docs"),
    ];
    assert_eq!(problems(&seen), all);
    assert_eq!(
        seen["end"],
        json!({ "at": "deliver.look", "omitted": ["deliver.push", "pr"] })
    );
    let quotas = seen["quotas"].as_array().unwrap();
    assert_eq!(
        quotas.len(),
        1,
        "one account for the only agent: {quotas:?}"
    );
    assert_eq!(quotas[0]["agents"].as_array().unwrap().len(), 1);
    assert_eq!(
        seen["repos"],
        json!([
            { "name": "app", "branch": "main", "commit": commit(&env.repo) },
            { "name": "docs", "branch": "writing", "commit": commit(&env.tmp.path().join("docs")) }
        ])
    );
    assert_eq!(seen["paused"], json!([]));

    // The launch refuses for the same reasons.
    let body = json!({ "orchestration": "release" });
    let (status, refused) = service
        .call(Method::POST, &executions(&task), Some(body))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused["error"]["code"], "cannot_finish");
    assert_eq!(problems(&refused["error"]), all);

    // It follows the repositories, and each one has its own reason.
    git(&env.repo, &["remote", "add", "origin", GITHUB]);
    let seen = preview(&service, json!({ "orchestration": "release" })).await;
    let app = ["pr", "app", "missing_program"].map(str::to_owned);
    assert!(problems(&seen).contains(&app), "{seen}");
    assert_eq!(problems(&seen).len(), 3);
    let only = json!({ "orchestration": "release", "repos": ["app"] });
    assert_eq!(problems(&preview(&service, only).await), [app]);

    // Nothing to end with, and nothing wrong.
    let seen = preview(&service, json!({ "orchestration": "no-review" })).await;
    assert_eq!(seen["end"], Value::Null);
    let seen = preview(&service, json!({ "orchestration": "fake-flow" })).await;
    assert!(problems(&seen).is_empty());

    // No run, no worktree, no setup command.
    let view = service
        .get(&format!("/projects/{PROJECT}/tasks/{task}"))
        .await;
    assert!(view["latest_execution"].is_null(), "{view}");
    assert!(!env.repo.join("ran.txt").exists());
    let (status, error) = service
        .call(
            Method::POST,
            "/launch-preview",
            Some(json!({ "projects": [PROJECT], "orchestration": "nope" })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["error"]["code"], "unknown_orchestration");
    service.shutdown();
}

#[tokio::test]
async fn a_run_ends_at_the_review_the_human_chose() {
    let env = env();
    let service = Running::start(config(&env));
    let task = service.new_task("Ship it").await;
    let start = |end: Value| {
        let body = json!({ "orchestration": "release", "end": end });
        let path = executions(&task);
        let service = &service;
        async move { service.call(Method::POST, &path, Some(body)).await }
    };

    // Not what the preview said: another review, or steps left out in silence.
    for wrong in [
        json!({ "at": "work", "omitted": ["deliver", "deliver.look", "deliver.push", "pr"] }),
        json!({ "at": "deliver.look", "omitted": ["pr"] }),
    ] {
        let (status, error) = start(wrong).await;
        assert_eq!(status, StatusCode::CONFLICT, "{error}");
        assert_eq!(error["error"]["code"], "plan_changed");
    }

    let end = json!({ "at": "deliver.look", "omitted": ["deliver.push", "pr"] });
    let (status, run) = start(end).await;
    assert_eq!(status, StatusCode::CREATED, "{run}");
    let id = run["id"].as_str().unwrap().to_owned();
    // The human still decides, and nothing is left after their review.
    let item = service.wait_for_inbox().await;
    assert_eq!(item["step"], "deliver.look", "{item}");
    let request = item["request"].as_str().unwrap();
    let (status, answer) = service
        .call(
            Method::POST,
            &format!("/inbox/{request}/answer"),
            Some(json!({ "kind": "approve" })),
        )
        .await;
    assert!(status.is_success(), "{answer}");
    let view = service.wait_for_status(&id, "succeeded").await;
    assert!(view["steps"].get("deliver.push").is_none(), "{view}");
    assert!(view["steps"].get("pr").is_none(), "{view}");
    service.shutdown();
}

#[tokio::test]
async fn a_planned_launch_keeps_the_end_that_was_chosen() {
    let env = env();
    let service = Running::start(config(&env));
    let task = service.new_task("Ship it tonight").await;
    let path = format!("/projects/{PROJECT}/tasks/{task}/schedule");
    let end = json!({ "at": "deliver.look", "omitted": ["deliver.push", "pr"] });
    let plan = |at: &str| json!({ "at": at, "orchestration": "release", "end": end });

    let (status, view) = service
        .call(Method::PUT, &path, Some(plan("2099-01-01T08:00:00Z")))
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["scheduled"]["end"], end);

    let (status, _) = service
        .call(Method::PUT, &path, Some(plan("2020-01-01T00:00:00Z")))
        .await;
    assert_eq!(status, StatusCode::OK);
    let item = service.wait_for_inbox().await;
    assert_eq!(item["step"], "deliver.look");
    service.shutdown();
}

#[tokio::test]
async fn a_planned_launch_takes_the_chosen_points_with_it() {
    let env = env();
    let service = Running::start(config(&env));
    let task = service.new_task("Points tonight").await;
    let points = format!("/tasks/{task}/points");
    for text in ["Blue button", "Left out", "Bigger title"] {
        let (status, body) = service
            .call(
                Method::POST,
                &points,
                Some(json!({ "text": text, "review": false })),
            )
            .await;
        assert!(status.is_success(), "{body}");
    }
    let detail = format!("/projects/{PROJECT}/tasks/{task}");
    let ids: Vec<u64> = service.get(&detail).await["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_u64().unwrap())
        .collect();
    let path = format!("{detail}/schedule");
    let plan = |at: &str, points: Vec<u64>| json!({ "at": at, "orchestration": "fake-flow", "points": points });

    // A point that does not exist is refused.
    let (status, body) = service
        .call(
            Method::PUT,
            &path,
            Some(plan("2099-01-01T08:00:00Z", vec![999])),
        )
        .await;
    assert!(status.is_client_error(), "{body}");

    // One changed after the plan is still part of it.
    let (status, view) = service
        .call(
            Method::PUT,
            &path,
            Some(plan("2099-01-01T08:00:00Z", vec![ids[0], ids[2]])),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let edit = json!({ "text": "Green button", "review": false, "replaces": ids[0] });
    let (status, body) = service.call(Method::POST, &points, Some(edit)).await;
    assert!(status.is_success(), "{body}");
    let view = service.get(&detail).await;
    let planned = view["scheduled"]["points"].as_array().unwrap().clone();
    assert_eq!(planned.len(), 2, "{view}");
    assert!(!planned.contains(&json!(ids[0])), "{view}");

    let planned = planned.iter().map(|p| p.as_u64().unwrap()).collect();
    let (status, _) = service
        .call(
            Method::PUT,
            &path,
            Some(plan("2020-01-01T00:00:00Z", planned)),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let sent = wait_for("the points to be sent", || async {
        let view = service.get(&detail).await;
        let points = view["points"].as_array().unwrap().clone();
        let mut sent: Vec<String> = points
            .iter()
            .filter(|p| !p["submitted"].is_null())
            .map(|p| p["text"].as_str().unwrap().to_owned())
            .collect();
        sent.sort();
        (!sent.is_empty()).then_some(sent)
    })
    .await;
    assert_eq!(sent, ["Bigger title", "Green button"]);
    service.shutdown();
}

#[tokio::test]
async fn a_paused_quota_is_told_and_refuses_nothing() {
    let env = env();
    let service = Running::start(env.config_with_script(crate::lifecycle::QUOTA_SCRIPT));
    let task = service.new_task("Out of quota").await;
    let execution = service.run(&task).await;
    service.wait_for_status(&execution, "paused_quota").await;
    let seen = wait_for("the pause", || async {
        let seen = preview(&service, json!({ "orchestration": "fake-flow" })).await;
        (seen["paused"] == json!(["fake"])).then_some(seen)
    })
    .await;
    assert!(problems(&seen).is_empty());
    service.shutdown();
}
