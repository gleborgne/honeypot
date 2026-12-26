//! The glance of a task in the lists and in its detail: tests, files, plans, points.

use std::path::Path;
use std::time::Instant;

use crate::common::*;
use crate::documents;
use honeypot_store::TaskLayout;
use serde_json::{Value, json};

/// Two stops for the human: between them, the test writes files as the agent would.
const TESTED: &str = r#"
turns:
  - events:
      - { type: message, text: "The parser is fixed. " }
      - { type: tool_call, id: t1, name: Bash, input: { command: "cd app && cargo test", description: "Run the tests" } }
      - { type: tool_result, id: t1, output: "test result: ok. 15 passed; 0 failed; 0 ignored", is_error: false }
      - { type: tool_call, id: e1, name: Write, input: { file_path: "src/hello.rs", content: "x" } }
      - { type: tool_result, id: e1, output: "ok", is_error: false }
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "make" } }
      - { type: tool_call, id: m1, name: Bash, input: { command: "make" } }
      - { type: tool_result, id: m1, output: "done", is_error: false }
      - { type: permission_requested, request_id: p2, tool: Bash, input: { command: "make install" } }
"#;

async fn glance(service: &Running, task: &str) -> Value {
    service.get(&format!("/tasks/{task}")).await["glance"].clone()
}

async fn exact_files(service: &Running, task: &str, count: u64) -> Value {
    wait_for(&format!("{count} files counted"), || async {
        let files = glance(service, task).await["files"].clone();
        (files["exact"] == true && files["count"] == count).then_some(files)
    })
    .await
}

fn write(folder: &Path, files: &[&str]) {
    for file in files {
        let path = folder.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "new\n").unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tests_and_files_of_a_run() {
    let env = Env::new();
    let service = Running::start(env.config_with_script(TESTED));
    let task = service.new_task("Fix the parser").await;
    let empty = glance(&service, &task).await;
    assert_eq!(empty["lead"], Value::Null);
    assert_eq!(empty["files"], Value::Null);
    assert_eq!(empty["agents"], json!([]));

    let execution = service.run(&task).await;
    let first = service.wait_for_inbox().await;
    let seen = glance(&service, &task).await;
    assert_eq!(seen["lead"]["execution"], execution.as_str(), "{seen}");
    assert_eq!(seen["said"]["text"], "The parser is fixed.");
    let tests = &seen["tests"];
    assert_eq!(
        (&tests["passed"], &tests["count"], &tests["source"]),
        (&json!(true), &json!(15), &json!("recognised"))
    );
    assert_eq!(tests["changes_since"], 1);
    assert_eq!(seen["agents"][0]["wait"], "permission", "{seen}");
    assert_eq!(seen["facts"][0]["kind"], "tests_passed");
    // The lists say the same as the detail.
    let list = service.get("/tasks").await;
    let listed = list["tasks"].as_array().or(list.as_array()).unwrap();
    assert_eq!(listed[0]["glance"]["tests"], *tests);

    // Until Git counted, the agent's word: one file.
    write(
        &env.worktree_of(&execution),
        &["src/hello.rs", "src/generated/a.rs", "src/generated/b.rs"],
    );
    let request = first["request"].as_str().unwrap();
    let answer = json!({ "decision": "allow_once" });
    service
        .post(&format!("/inbox/{request}/answer"), answer)
        .await;
    exact_files(&service, &task, 3).await;
    service.shutdown();

    // The count was in memory: made again at the start, for the worktree that is still there.
    let service = Running::start(env.config_with_script(TESTED));
    exact_files(&service, &task, 3).await;
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn plans_points_and_documents() {
    let env = Env::new();
    let s = documents::start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let points = format!("/tasks/{}/points", s.task);
    for text in ["The menu is slow", "The logo is blurred"] {
        let body = json!({ "text": text, "review": false, "replaces": null });
        s.service.post(&points, body).await;
    }
    let plan = json!({
        "name": "plan", "kind": "plan", "title": "Plan", "summary": "In two parts.",
        "content": "# Plan",
        "items": [{ "id": "1", "title": "Queries" }, { "id": "2", "title": "Images" }],
    });
    lead.ok("publish_document", plan).await;
    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    let first = task["points"][0]["id"].as_u64().unwrap();
    let send = json!({ "ids": [first] });
    s.service.post(&format!("{points}/send"), send).await;
    crate::points_sending::wait_state(&s, first, "doing").await;
    for (item, status) in [
        ("plan#1".to_owned(), "done"),
        ("plan#2".to_owned(), "doing"),
        (format!("task-points#{first}"), "done"),
    ] {
        let update = json!({ "item": item, "status": status, "note": "Merged." });
        lead.ok("update_item", update).await;
    }

    let task = s.service.get(&format!("/tasks/{}", s.task)).await;
    let published = &task["document_names"][0]["published_at"];
    assert!(published.is_string(), "{task}");
    let glance = &task["glance"];
    let shown = &glance["plans"][0];
    assert_eq!(
        (&shown["kind"], &shown["owner"], &shown["current"]),
        (&json!("plan"), &json!("plan"), &json!("Images"))
    );
    assert_eq!(
        (&shown["done"], &shown["doing"], &shown["total"]),
        (&json!(1), &json!(1), &json!(2))
    );
    let count = &glance["points"];
    assert_eq!((&count["todo"], &count["to_check"]), (&json!(1), &json!(1)));
    assert_eq!(count["next"][0]["number"], 2);
    assert_eq!(count["next"][0]["text"], "The logo is blurred");
    let facts = glance["facts"].as_array().unwrap();
    let kinds: Vec<&str> = facts.iter().filter_map(|f| f["kind"].as_str()).collect();
    assert_eq!(kinds, ["point_done", "step_done", "document_published"]);
    assert_eq!(facts[0]["number"], 1);
    s.service.shutdown();
}

/// Copies the folder of a task under other ids.
fn copy_task(env: &Env, from: &TaskLayout, ids: &[(String, String)]) {
    let renamed = |text: &str| {
        ids.iter()
            .fold(text.to_owned(), |text, (old, new)| text.replace(old, new))
    };
    let mut folders = vec![from.dir().to_owned()];
    let to = env.layout.tasks_dir();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let below = path.strip_prefix(&to).unwrap().to_string_lossy();
            let target = to.join(renamed(&below));
            if path.is_dir() {
                std::fs::create_dir_all(target).unwrap();
                folders.push(path);
            } else {
                let text = std::fs::read_to_string(&path).unwrap();
                std::fs::write(target, renamed(&text)).unwrap();
            }
        }
    }
}

/// Run by hand, in release: `cargo test -p honeypot-service --release --test it glance --
/// --ignored --nocapture`.
#[ignore = "a measure, not a check"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn how_long_a_hundred_tasks_take() {
    let env = Env::new();
    let mut script = String::from("turns:\n  - events:\n");
    for n in 0..300 {
        script.push_str(&format!(
            "      - {{ type: message, text: \"Step {n} is done. \" }}\n      \
             - {{ type: tool_call, id: w{n}, name: Write, input: {{ file_path: \"src/{n}.rs\" }} }}\n      \
             - {{ type: tool_result, id: w{n}, output: ok, is_error: false }}\n"
        ));
    }
    script.push_str(
        "      - { type: tool_call, id: a, name: write_artifact, input: { name: plan.md, content: x } }\n",
    );
    let service = Running::start(env.config_with_script(&script));
    let task = service.new_task("Many").await;
    let execution = service.run(&task).await;
    service.wait_for_inbox().await;
    let cancel = format!("/executions/{execution}/cancel");
    service.post(&cancel, json!({})).await;
    service.wait_for_status(&execution, "cancelled").await;
    service.shutdown();
    let folder = env.task_folder(&task);
    // The end of an id names the folders.
    let id = |old: &str, n: usize| format!("{}{n:08x}", &old[..old.len() - 8]);
    let end = |id: &str| id[id.len() - 8..].to_owned();
    for n in 1..100 {
        let (new_task, new_run) = (id(&task, n), id(&execution, n + 1000));
        let ids = [
            (task.clone(), new_task.clone()),
            (execution.clone(), new_run.clone()),
            (end(&task), end(&new_task)),
            (end(&execution), end(&new_run)),
        ];
        let to = folder.name().replace(&end(&task), &end(&new_task));
        std::fs::create_dir_all(env.layout.tasks_dir().join(to)).unwrap();
        copy_task(&env, &folder, &ids);
    }

    let service = Running::start(env.config_with_script(&script));
    let mut times = Vec::new();
    for _ in 0..30 {
        let start = Instant::now();
        let list = service.get("/tasks").await;
        times.push(start.elapsed());
        let listed = list["tasks"].as_array().or(list.as_array()).unwrap();
        assert_eq!(listed.len(), 100);
        assert_eq!(listed[99]["glance"]["files"]["count"], 300);
    }
    // The first one reads the journals.
    let first = times.remove(0);
    times.sort_unstable();
    println!(
        "GET /tasks, 100 tasks: median {:?}, longest {:?}, the first one {first:?}",
        times[times.len() / 2],
        times[times.len() - 1]
    );
    service.shutdown();
}
