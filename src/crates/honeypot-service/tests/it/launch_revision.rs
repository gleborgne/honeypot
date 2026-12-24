//! What starts is what the human was shown: a launch may carry the revision it was decided on.
//! And the folders of this machine, which a phone must not read about.

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::{Env, PROJECT, Running, wait_for};

const RELEASE: &str = "
name: release
steps:
  - { id: work, type: agent, agent: fake-analyst, input: task.md, output: plan.md }
  - { id: deliver, type: orchestration, use: deliver }
";

const DELIVER: &str = "
name: deliver
steps:
  - { id: look, type: human_gate, kind: review }
";

const DELIVER_AND_CHECK: &str = "
name: deliver
steps:
  - { id: check, type: action, action: run_checks }
  - { id: look, type: human_gate, kind: review }
";

async fn revision(service: &Running) -> String {
    let effects = service
        .get(&format!("/projects/{PROJECT}/launch-effects"))
        .await;
    let revision = effects["release"]["revision"].as_str();
    revision.expect("a revision").to_owned()
}

#[tokio::test]
async fn a_recipe_that_changed_since_it_was_shown_does_not_start() {
    let env = Env::new();
    let write = |name: &str, text: &str| {
        std::fs::write(env.root.join(format!("orchestrations/{name}.yaml")), text).unwrap();
    };
    write("release", RELEASE);
    write("deliver", DELIVER);
    let service = env.start();
    let task = service.new_task("Ship it").await;
    let runs = format!("/projects/{PROJECT}/tasks/{task}/executions");
    let start = async |revision: Option<&str>| {
        let body = json!({ "orchestration": "release", "revision": revision });
        service.call(Method::POST, &runs, Some(body)).await
    };

    // Only the recipe it calls changes.
    let shown = revision(&service).await;
    write("deliver", DELIVER_AND_CHECK);
    service.post("/catalog/reload", json!({})).await;
    let now = wait_for("the new recipe", async || {
        Some(revision(&service).await).filter(|now| *now != shown)
    })
    .await;

    let (status, refused) = start(Some(&shown)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(refused["error"]["code"], "recipe_changed");
    assert_eq!(service.get(&runs).await, json!([]), "nothing started");

    let (status, started) = start(Some(&now)).await;
    assert!(status.is_success(), "{started}");
    service.shutdown();
}

#[tokio::test]
async fn the_folders_of_this_machine_are_named() {
    let env = Env::new();
    let service = env.start();
    let folders: Vec<String> = match service.get("/folders").await {
        Value::Array(folders) => folders
            .iter()
            .map(|folder| folder.as_str().unwrap().replace('\\', "/"))
            .collect(),
        other => panic!("a list: {other}"),
    };
    for folder in [env.layout.root(), &env.root, &env.repo] {
        let folder = folder.display().to_string().replace('\\', "/");
        assert!(folders.contains(&folder), "{folder} in {folders:?}");
    }
    let home = std::env::home_dir().unwrap().display().to_string();
    assert!(folders.contains(&home.replace('\\', "/")), "{folders:?}");
    service.shutdown();
}
