//! What agents do with the tasks and the settings, and how the agents of two tasks write to
//! each other.

use crate::common::puppet::Puppet;
use crate::common::*;
use crate::documents::{Setup, start_with};
use serde_json::{Value, json};

async fn setup(env: &Env) -> (Setup, Puppet) {
    let s = start_with(env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    (s, lead)
}

/// A second task of the project, with its own lead at work. Returns its id, its run and the
/// agent.
async fn second(s: &Setup) -> (String, String, Puppet) {
    let task = s.service.new_task("Write the manual").await;
    let run = s
        .service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/executions"),
            json!({ "orchestration": "agent:lead" }),
        )
        .await;
    let lead = s.puppets.wait("lead", 1).await;
    (task, run["id"].as_str().unwrap().to_owned(), lead)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_creates_a_task_that_waits_for_the_human() {
    let env = Env::no_repo();
    let (s, lead) = setup(&env).await;
    let draft = json!({
        "title": "Compress the images",
        "description": "They weigh 4 MB.",
        "success_criteria": ["under 200 KB"],
    });
    let created = lead.ok("create_task", draft.clone()).await;
    let id = created["task"].as_str().unwrap();

    let task = s.service.get(&format!("/tasks/{id}")).await;
    assert_eq!(task["title"], "Compress the images");
    assert_eq!(task["success_criteria"], json!(["under 200 KB"]));
    assert_eq!(task["projects"], json!([PROJECT]));
    assert_eq!(task["column"], "todo");
    assert_eq!(task["executions"], json!([]), "nothing starts");
    let notes = s.service.get(&format!("/tasks/{id}/notes")).await;
    assert!(notes.to_string().contains(&s.task), "{notes}");

    // Sent again: the first one is named instead of a second one.
    let twice = lead.refused("create_task", draft).await;
    assert!(twice.contains(id), "{twice}");
    lead.refused("create_task", json!({ "title": " ", "description": "" }))
        .await;
    let elsewhere = json!({ "title": "X", "description": "", "project": "other" });
    let error = lead.refused("create_task", elsewhere).await;
    assert!(error.contains(PROJECT), "{error}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_reads_and_annotates_the_tasks_of_its_projects_only() {
    let env = Env::no_repo();
    let (s, lead) = setup(&env).await;
    let other = s.service.new_task("Write the manual").await;
    let hidden = s.service.post("/tasks", json!({ "title": "Secret" })).await;
    let hidden = hidden["id"].as_str().unwrap();

    let mine = lead.ok("read_task", json!({})).await;
    assert_eq!(mine["id"], s.task.as_str());
    assert_eq!(mine["yours"], true);
    assert_eq!(mine["description"], "Print hello on start.");

    let list = lead.ok("list_tasks", json!({})).await;
    let ids: Vec<&Value> = list["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| &t["id"])
        .collect();
    assert_eq!(ids.len(), 2, "{list}");
    assert!(ids.contains(&&json!(other)), "{list}");
    let closed = lead.ok("list_tasks", json!({ "closed": true })).await;
    assert_eq!(closed["tasks"], json!([]));

    // By its title too, as the human says it.
    let note = json!({ "task": "write the manual", "text": "Say how to log in." });
    assert_eq!(lead.ok("add_task_note", note).await["task"], other.as_str());
    let read = lead.ok("read_task", json!({ "task": other })).await;
    let notes = read["notes"].as_str().unwrap();
    assert!(notes.contains("Say how to log in."), "{notes}");
    assert!(notes.contains(&s.task), "signed: {notes}");

    for name in [hidden, "Secret", "nothing"] {
        lead.refused("read_task", json!({ "task": name })).await;
        let note = json!({ "task": name, "text": "Hello." });
        lead.refused("add_task_note", note).await;
    }
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_reads_the_settings_without_the_phones() {
    let env = Env::no_repo();
    let (s, lead) = setup(&env).await;
    let settings = lead.ok("read_settings", json!({})).await;
    assert_eq!(settings["machine"]["long_wait_minutes"], 15);
    assert!(settings["machine"].get("mobile").is_none(), "{settings}");
    assert_eq!(settings["projects"][0]["id"], PROJECT);
    assert_eq!(settings["you"]["task"], s.task.as_str());
    assert_eq!(settings["you"]["run"], s.run.as_str());
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_agents_of_two_tasks_write_to_each_other_by_id() {
    let env = Env::no_repo();
    let (s, lead) = setup(&env).await;
    let (task, run, other) = second(&s).await;
    let prompt = other.prompts()[0].clone();
    assert!(prompt.contains(&task) && prompt.contains(&run), "{prompt}");

    let me = lead.ok("list_agents", json!({})).await;
    assert_eq!(me["you"], format!("lead-1 of {}", s.run));
    assert_eq!(me["task"], s.task.as_str());

    // The address of the agent is in its task.
    let read = lead.ok("read_task", json!({ "task": task })).await;
    let address = read["runs"][0]["live_agents"][0]["address"].clone();
    assert_eq!(address, format!("lead-1 of {run}"));
    let ask = json!({ "to": address, "body": "Which port?", "needs_reply": true });
    let asked = lead.ok("send_message", ask).await;
    let got = other.ok("read_messages", json!({})).await;
    let message = &got["messages"][0];
    assert_eq!(message["body"], "Which port?");
    assert_eq!(message["from"], me["you"]);

    let answer = json!({ "to": message["from"], "body": "8080", "reply_to": message["id"] });
    other.ok("send_message", answer).await;
    let got = lead.ok("read_messages", json!({})).await;
    assert_eq!(got["messages"][0]["body"], "8080");
    assert_eq!(got["messages"][0]["reply_to"], asked["id"]);

    // The id of the task is enough: whoever is in charge there reads it.
    let news = json!({ "to": task, "body": "The port changed." });
    lead.ok("send_message", news).await;
    let got = other.ok("read_messages", json!({})).await;
    assert_eq!(got["messages"][0]["body"], "The port changed.");
    s.service.shutdown();
}
