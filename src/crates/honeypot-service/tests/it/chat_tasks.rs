//! What the agent of a free chat does with the tasks of its project.

use crate::common::puppet::Puppet;
use crate::common::*;
use crate::documents::{Setup, start_with};
use serde_json::{Value, json};

/// A task at work in the project, and a chat whose agent listens. Returns the id of the chat.
async fn setup(env: &Env) -> (Setup, String, Puppet) {
    let s = start_with(env, "agent:lead").await;
    s.puppets.wait("lead", 0).await;
    let chats = format!("/projects/{PROJECT}/chats");
    let chat = s.service.post(&chats, json!({ "harness": "fake" })).await;
    let id = chat["id"].as_str().unwrap().to_owned();
    let hi = json!({ "text": "Hi" });
    s.service.post(&format!("/chats/{id}/messages"), hi).await;
    let agent = s.puppets.wait("chat", 0).await;
    (s, id, agent)
}

fn ids(list: &Value) -> Vec<&str> {
    let tasks = list["tasks"].as_array().unwrap();
    tasks.iter().filter_map(|t| t["id"].as_str()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_creates_a_task_that_waits_for_the_human() {
    let env = Env::no_repo();
    let (s, chat, agent) = setup(&env).await;
    let draft = json!({
        "title": "Compress the images",
        "description": "They weigh 4 MB.",
        "success_criteria": ["under 200 KB"],
    });
    let created = agent.ok("create_task", draft.clone()).await;
    let id = created["task"].as_str().unwrap();

    let task = s.service.get(&format!("/tasks/{id}")).await;
    assert_eq!(task["title"], "Compress the images");
    assert_eq!(task["success_criteria"], json!(["under 200 KB"]));
    assert_eq!(task["projects"], json!([PROJECT]));
    assert_eq!(task["column"], "todo");
    assert_eq!(task["executions"], json!([]), "nothing starts");
    let notes = s.service.get(&format!("/tasks/{id}/notes")).await;
    assert!(notes.to_string().contains(&chat), "signed: {notes}");

    let twice = agent.refused("create_task", draft).await;
    assert!(twice.contains(id), "{twice}");
    let untitled = json!({ "title": " ", "description": "" });
    agent.refused("create_task", untitled).await;
    let elsewhere = json!({ "title": "X", "description": "", "project": "other" });
    let error = agent.refused("create_task", elsewhere).await;
    assert!(error.contains(PROJECT), "{error}");
    let here = json!({ "title": "Y", "description": "", "project": PROJECT });
    agent.ok("create_task", here).await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_reads_the_tasks_of_its_project_and_adds_points() {
    let env = Env::no_repo();
    let (s, _, agent) = setup(&env).await;
    let hidden = s.service.post("/tasks", json!({ "title": "Secret" })).await;
    let hidden = hidden["id"].as_str().unwrap();

    let list = agent.ok("list_tasks", json!({})).await;
    assert_eq!(ids(&list), [s.task.as_str()], "{list}");
    let closed = agent.ok("list_tasks", json!({ "closed": true })).await;
    assert!(ids(&closed).is_empty(), "{closed}");

    // By its title, as the user says it.
    let point = json!({ "task": "speed up the site", "text": "Say how fast it is." });
    let added = agent.ok("add_point", point).await;
    assert_eq!(added["task"], s.task.as_str());
    assert_eq!(added["point"]["number"], 1);
    assert_eq!(added["point"]["state"], "available", "it waits");
    let points = s.service.get(&format!("/tasks/{}/points", s.task)).await;
    assert_eq!(points[0]["text"], "Say how fast it is.");

    let read = agent.ok("read_task", json!({ "task": s.task })).await;
    assert_eq!(read["description"], "Print hello on start.");
    assert_eq!(read["points"], json!([added["point"]]));

    let empty = json!({ "task": s.task, "text": " " });
    agent.refused("add_point", empty).await;
    for name in [hidden, "Secret", "nothing"] {
        agent.refused("read_task", json!({ "task": name })).await;
        let point = json!({ "task": name, "text": "Hello." });
        agent.refused("add_point", point).await;
    }
    // It has no task of its own.
    let error = agent.refused("read_task", json!({})).await;
    assert!(error.contains("list_tasks"), "{error}");
    s.service.shutdown();
}
