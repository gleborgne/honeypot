//! What starts is what the human was shown: a launch may carry the revision it was decided on.
//! And the folders of this machine, which a phone must not read about.

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::{Env, PROJECT, Running, git, wait_for};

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_linked_repositories_are_part_of_what_was_shown() {
    let env = Env::new();
    std::fs::write(env.root.join("orchestrations/release.yaml"), RELEASE).unwrap();
    std::fs::write(env.root.join("orchestrations/deliver.yaml"), DELIVER).unwrap();
    let other = env.tmp.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    std::fs::write(other.join("README.md"), "other\n").unwrap();
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", "initial"]);
    let config = env.root.join("projects/second/project.yaml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let path = other.display().to_string().replace('\\', "/");
    let second = format!("name: Second\nrepos:\n  - name: site\n    path: '{path}'\n");
    std::fs::write(&config, &second).unwrap();

    let service = env.start();
    let task = service.new_task("Ship it").await;
    service.post("/projects", json!({ "id": "second" })).await;
    let of_task = async || {
        let effects = service.get(&format!("/tasks/{task}/launch-effects")).await;
        effects["release"]["revision"].as_str().unwrap().to_owned()
    };
    let runs = format!("/tasks/{task}/executions");
    let start = async |revision: &str| {
        let body = json!({ "orchestration": "release", "revision": revision });
        service.call(Method::POST, &runs, Some(body)).await
    };

    // Alone in its project, a task starts what the form of a new task shows.
    let alone = of_task().await;
    assert_eq!(alone, revision(&service).await);

    // A project is linked.
    let link = json!({ "projects": [PROJECT, "second"] });
    let (status, view) = service
        .call(Method::PUT, &format!("/tasks/{task}/projects"), Some(link))
        .await;
    assert!(status.is_success(), "{view}");
    let linked = of_task().await;
    let (status, refused) = start(&alone).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(refused["error"]["code"], "recipe_changed");

    // Its repository gets a command to run first.
    std::fs::write(&config, format!("{second}    setup: git --version\n")).unwrap();
    service.post("/catalog/reload", json!({})).await;
    let now = wait_for("the new command", async || {
        Some(of_task().await).filter(|now| *now != linked)
    })
    .await;
    let (status, refused) = start(&linked).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(refused["error"]["code"], "recipe_changed");
    assert_eq!(service.get(&runs).await, json!([]), "nothing started");

    let (status, started) = start(&now).await;
    assert!(status.is_success(), "{started}");
    service.shutdown();
}

#[tokio::test]
async fn the_words_of_a_runner_come_with_its_revision() {
    let env = Env::new();
    let described = RELEASE.replace("name: release", "name: release\ndescription: Ships it");
    std::fs::write(env.root.join("orchestrations/release.yaml"), described).unwrap();
    std::fs::write(env.root.join("orchestrations/deliver.yaml"), DELIVER).unwrap();
    let service = env.start();
    let effects = service
        .get(&format!("/projects/{PROJECT}/launch-effects"))
        .await;
    let recipe = &effects["release"];
    assert_eq!(recipe["description"], "Ships it", "{effects}");
    assert_eq!(recipe["steps"], 2);
    assert_eq!(recipe["harness"], Value::Null);
    let agent = &effects["agent:fake-analyst"];
    assert_eq!(agent["harness"], "fake", "{effects}");
    assert!(agent["revision"].is_string());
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
