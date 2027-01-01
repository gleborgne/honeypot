//! The end of a recipe that publishes: the push, the pull request, and the refusal to start
//! what could never finish. No real site: a bare repository and a stand-in for `gh`.

use std::path::PathBuf;
use std::sync::Arc;

use honeypot_service::ServiceConfig;
use honeypot_workspace::git_host::CliGitHost;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::{Env, PROJECT, Running, git};

#[path = "../../../honeypot-workspace/tests/support/fake_site.rs"]
// The tests of the workspace crate use the rest of it.
#[allow(dead_code)]
mod fake_site;
use fake_site::{Tool, publish_to};

const GITHUB: &str = "https://github.com/acme/shop.git";

const PUBLISH: &str = "
name: publish
steps:
  - { id: work, type: agent, agent: fake-analyst, input: task.md, output: plan.md }
  - { id: save, type: action, action: run_command, command: \"git add -A && git -c user.name=T -c user.email=t@example.com -c commit.gpgsign=false commit -q --allow-empty -m work\" }
  - { id: push, type: action, action: git_push }
  - { id: pr, type: action, action: create_pr, output: pr.txt }
";

/// The recipe above, called by another one.
const NESTED: &str = "
name: nested
steps:
  - { id: deliver, type: orchestration, use: publish }
";

const WAIT: &str = "
name: wait
steps:
  - { id: work, type: agent, agent: fake-analyst, input: task.md, output: plan.md }
  - { id: ci, type: action, action: wait_ci }
";

fn env() -> Env {
    let env = Env::new();
    for (name, text) in [("publish", PUBLISH), ("nested", NESTED), ("wait", WAIT)] {
        let file = env.root.join(format!("orchestrations/{name}.yaml"));
        std::fs::write(file, text).unwrap();
    }
    env
}

fn config(env: &Env, host: CliGitHost) -> ServiceConfig {
    let mut config = env.config();
    config.git_host = Arc::new(host);
    config
}

fn nothing_installed() -> CliGitHost {
    CliGitHost::with_programs("no-such-gh", "no-such-az")
}

async fn launch(service: &Running, task: &str, recipe: &str) -> (StatusCode, Value) {
    let path = format!("/projects/{PROJECT}/tasks/{task}/executions");
    let body = json!({ "orchestration": recipe, "mode": "worktree" });
    service.call(Method::POST, &path, Some(body)).await
}

#[tokio::test]
async fn a_recipe_that_pushes_and_opens_a_pull_request_finishes() {
    let env = env();
    let bare = env.tmp.path().join("remote.git");
    publish_to(&env.repo, GITHUB, &bare);
    let gh = Tool::gh();
    let service = Running::start(config(&env, gh.host()));
    let task = service.new_task("Say \"hello\"").await;

    for recipe in ["publish", "nested"] {
        let (status, run) = launch(&service, &task, recipe).await;
        assert_eq!(status, StatusCode::CREATED, "{run}");
        let id = run["id"].as_str().unwrap();
        service.wait_for_status(id, "succeeded").await;
        // The branch of the run is on the remote.
        git(&bare, &["rev-parse", "--verify", &env.branch_of(id)]);
    }
    assert_eq!(gh.read("title.txt"), "Say \"hello\"");
    service.shutdown();
}

#[tokio::test]
async fn a_recipe_with_a_step_certain_to_fail_does_not_start() {
    let env = env();
    let service = Running::start(config(&env, nothing_installed()));
    let task = service.new_task("Say hello").await;
    let refused = |answer: (StatusCode, Value)| {
        let (status, body) = answer;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"]["code"], "cannot_finish");
        let of = |key: &str| body["error"][key].as_str().unwrap_or_default().to_owned();
        [of("step"), of("repo"), of("missing"), of("name")]
    };

    let why = refused(launch(&service, &task, "wait").await);
    assert_eq!(why, ["ci", "", "wait_ci", ""]);
    let why = refused(launch(&service, &task, "publish").await);
    assert_eq!(why, ["push", "app", "no_remote", ""]);
    // The steps of a recipe called by another one count too, under their full name.
    let why = refused(launch(&service, &task, "nested").await);
    assert_eq!(why, ["deliver.push", "app", "no_remote", ""]);

    git(
        &env.repo,
        &["remote", "add", "origin", "https://gitlab.com/a/b"],
    );
    let why = refused(launch(&service, &task, "publish").await);
    assert_eq!(why, ["pr", "app", "unsupported_host", "gitlab.com"]);

    git(&env.repo, &["remote", "set-url", "origin", GITHUB]);
    let why = refused(launch(&service, &task, "publish").await);
    assert_eq!(why, ["pr", "app", "missing_program", "gh"]);

    // A planned launch is refused when it is planned, not at night.
    let path = format!("/projects/{PROJECT}/tasks/{task}/schedule");
    let plan = json!({ "at": "2099-01-01T08:00:00Z", "orchestration": "publish" });
    let why = refused(service.call(Method::PUT, &path, Some(plan)).await);
    assert_eq!(why, ["pr", "app", "missing_program", "gh"]);

    // No agent ran, and the task starts as before with another recipe.
    let view = service
        .get(&format!("/projects/{PROJECT}/tasks/{task}"))
        .await;
    assert_eq!(view["executions"].as_array().map_or(0, Vec::len), 0);
    service.run(&task).await;
    service.shutdown();
}

/// The worktree of the run of a task, and its path in the API.
async fn worktree(service: &Running, env: &Env, task: &str, run: &str) -> (PathBuf, String) {
    let places = service.get(&format!("/tasks/{task}/places")).await;
    let places = places["places"].as_array().unwrap();
    let place = places.iter().find(|p| p["kind"] == "worktree").unwrap();
    let path = format!("/tasks/{task}/places/{}", place["id"].as_str().unwrap());
    (env.worktree_of(run), path)
}

async fn state_of(service: &Running, task: &str) -> Value {
    let places = service.get(&format!("/tasks/{task}/places")).await;
    let places = places["places"].as_array().unwrap();
    let place = places.iter().find(|p| p["kind"] == "worktree").unwrap();
    place["git"].clone()
}

fn code(answer: &(StatusCode, Value)) -> &str {
    answer.1["error"]["code"].as_str().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_proposes_the_work_as_a_pull_request() {
    let env = env();
    for (key, value) in [("user.name", "Ada"), ("user.email", "ada@example.com")] {
        git(&env.repo, &["config", key, value]);
    }
    let bare = env.tmp.path().join("remote.git");
    publish_to(&env.repo, GITHUB, &bare);
    let all = "+refs/heads/*:refs/remotes/origin/*";
    git(&env.repo, &["config", "remote.origin.fetch", all]);
    let gh = Tool::gh();
    let service = Running::start(config(&env, gh.host()));
    let task = service.new_task("Say hello").await;
    let run = service.run(&task).await;
    service.wait_for_inbox().await;
    let (dir, at) = worktree(&service, &env, &task, &run).await;
    std::fs::write(dir.join("hello.txt"), "hello\n").unwrap();
    let url = format!("{at}/pull-request");
    let propose = |body: Value| service.call(Method::POST, &url, Some(body));

    let before = state_of(&service, &task).await;
    assert_eq!(before["can_propose"], true);
    assert_eq!(before["pull_request"], Value::Null);
    // Files not committed never stay behind in silence.
    let got = propose(json!({ "title": "Say hello" })).await;
    assert_eq!(code(&got), "uncommitted_changes");
    let got = propose(json!({ "title": " " })).await;
    assert_eq!(code(&got), "empty_title");
    // The code moved since the human looked at it: nothing is committed.
    std::fs::write(dir.join("hello.txt"), "hello you\n").unwrap();
    let body = json!({ "title": "Say hello", "body": "What changed", "message": "Say hello",
        "seen": before["revision"] });
    assert_eq!(code(&propose(body.clone()).await), "work_changed");
    assert_eq!(gh.read("title.txt"), "");

    let mut body = body;
    body["seen"] = state_of(&service, &task).await["revision"].clone();
    let (status, made) = propose(body).await;
    assert_eq!(status, StatusCode::OK, "{made}");
    assert_eq!(made["url"], "https://github.com/acme/shop/pull/7");
    assert_eq!(gh.read("title.txt"), "Say hello");
    git(&bare, &["rev-parse", "--verify", &env.branch_of(&run)]);
    let after = state_of(&service, &task).await;
    assert_eq!(after["pull_request"], made["url"]);
    assert_eq!(
        (&after["files"], &after["unpushed"]),
        (&json!([]), &json!(0))
    );

    // More work goes to the same one, written once.
    std::fs::write(dir.join("more.txt"), "more\n").unwrap();
    let (status, again) = propose(json!({ "title": "Say hello", "message": "More" })).await;
    assert_eq!((status, &again["url"]), (StatusCode::OK, &made["url"]));
    let thread = service.get(&format!("/tasks/{task}/thread")).await;
    let entries = thread["entries"].as_array().unwrap();
    let told = entries.iter().filter(|e| e["kind"] == "delivered").count();
    assert_eq!(told, 1);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_request_that_cannot_be_opened_sends_nothing() {
    let env = env();
    let bare = env.tmp.path().join("remote.git");
    publish_to(&env.repo, GITHUB, &bare);
    let service = Running::start(config(&env, nothing_installed()));
    let task = service.new_task("Say hello").await;
    let run = service.run(&task).await;
    service.wait_for_inbox().await;
    let (dir, at) = worktree(&service, &env, &task, &run).await;
    std::fs::write(dir.join("hello.txt"), "hello\n").unwrap();
    assert_eq!(state_of(&service, &task).await["can_propose"], false);
    let body = json!({ "title": "Say hello", "message": "Say hello" });
    let got = service
        .call(Method::POST, &format!("{at}/pull-request"), Some(body))
        .await;
    assert_eq!(code(&got), "pull_request_unavailable");
    let files = &state_of(&service, &task).await["files"];
    assert_eq!(files.as_array().map(Vec::len), Some(1));
    service.shutdown();
}
