//! The conversation of a project: its agent only reads, and its ideas wait for a click.

use crate::common::puppet::Puppet;
use crate::common::*;
use crate::documents::{Setup, start_with};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const TALK: &str = "/projects/demo/conversation";

/// A task at work, and the conversation whose agent listens.
async fn setup(env: &Env) -> (Setup, Puppet, Puppet) {
    let s = start_with(env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    assert_eq!(s.service.get(TALK).await["chat"], Value::Null);
    let talk = s.service.post(TALK, json!({})).await;
    let again = s.service.post(TALK, json!({})).await;
    assert_eq!(talk["chat"], again["chat"], "one per project");
    let chat = talk["chat"].as_str().unwrap();
    let text = json!({ "text": "The board is slow, and the guide is old." });
    s.service
        .post(&format!("/chats/{chat}/messages"), text)
        .await;
    let agent = s.puppets.wait("chat", 0).await;
    (s, agent, lead)
}

async fn cards(s: &Setup) -> Vec<Value> {
    let talk = s.service.get(TALK).await;
    talk["cards"].as_array().unwrap().clone()
}

async fn count(s: &Setup) -> usize {
    let all = s.service.get("/projects/demo/tasks").await;
    all.as_array().unwrap().len()
}

fn card(id: &Value, what: &str) -> String {
    format!("{TALK}/cards/{}/{what}", id.as_str().unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idea_becomes_a_task_when_the_user_says_so() {
    let env = Env::no_repo();
    let (s, agent, _) = setup(&env).await;
    let guide = json!({ "title": "Update the guide", "description": "It shows the old board." });
    agent.ok("create_task", guide.clone()).await;
    agent.ok("create_task", guide).await;
    let other = json!({ "title": "Another idea", "description": "" });
    agent.ok("create_task", other).await;
    assert_eq!(count(&s).await, 1, "nothing is created");
    let all = cards(&s).await;
    assert_eq!(all.len(), 2, "the same idea is one card: {all:?}");

    // One it already has.
    let known = json!({ "title": "Speed up the site", "description": "" });
    agent.refused("create_task", known).await;

    let made = s
        .service
        .post(&card(&all[0]["id"], "accept"), json!({}))
        .await;
    let task = s
        .service
        .get(&format!("/tasks/{}", made["task"].as_str().unwrap()))
        .await;
    assert_eq!(task["title"], "Update the guide");
    assert_eq!(task["column"], "todo");
    let (status, error) = s
        .service
        .call(
            Method::POST,
            &card(&all[0]["id"], "accept"),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "card_answered");

    // A recipe that does not exist leaves the card as it is.
    let bad = Some(json!({ "launch": "nope" }));
    let path = card(&all[1]["id"], "accept");
    s.service.call(Method::POST, &path, bad).await;
    assert_eq!(cards(&s).await[1]["state"], "waiting");
    let launched = s
        .service
        .post(&path, json!({ "launch": "agent:lead" }))
        .await;
    assert_eq!(launched.get("launch_error"), None, "{launched}");
    s.puppets.wait("lead", 1).await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_reaches_the_agent_of_the_task_after_a_click() {
    let env = Env::no_repo();
    let (s, agent, _lead) = setup(&env).await;
    let point = json!({ "task": s.task, "text": "Measure the board too." });
    agent.ok("add_point", point.clone()).await;
    let points = format!("/tasks/{}/points", s.task);
    assert_eq!(s.service.get(&points).await, json!([]));
    let one = &cards(&s).await[0];
    assert_eq!(one["kind"], "message");
    s.service.post(&card(&one["id"], "accept"), json!({})).await;
    assert_eq!(cards(&s).await[0]["state"], "accepted");
    wait_for("the message in the task", || async {
        let thread = s.service.get(&format!("/tasks/{}/thread", s.task)).await;
        let there = thread.to_string().contains("Measure the board too.");
        there.then_some(())
    })
    .await;

    agent.ok("add_point", point).await;
    let two = cards(&s).await[1]["id"].clone();
    let (status, _) = s
        .service
        .call(Method::POST, &card(&two, "dismiss"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(cards(&s).await[1]["state"], "dismissed");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_card_for_a_closed_task_reopens_it_after_the_click() {
    let env = Env::no_repo();
    let (s, agent, lead) = setup(&env).await;
    lead.end_turn();
    let task = format!("/tasks/{}", s.task);
    s.service.approve_and_close(&s.task, &s.run).await;

    let point = json!({ "task": s.task, "text": "Measure the board too." });
    agent.ok("add_point", point).await;
    assert!(s.service.get(&task).await["closed_at"].is_string());
    let id = cards(&s).await[0]["id"].clone();
    s.service.post(&card(&id, "accept"), json!({})).await;
    assert!(s.service.get(&task).await["closed_at"].is_null());
    let again = s.puppets.wait("lead", 1).await;
    let prompt = again.prompts().join("\n");
    assert!(prompt.contains("Measure the board too."), "{prompt}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_has_its_own_place_until_it_starts_over() {
    let env = Env::no_repo();
    let (s, _agent, _) = setup(&env).await;
    let chats = "/projects/demo/chats";
    assert_eq!(s.service.get(chats).await, json!([]));
    let (status, _) = s.service.call(Method::DELETE, TALK, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let empty = s.service.get(TALK).await;
    assert_eq!(
        (&empty["chat"], &empty["cards"]),
        (&Value::Null, &json!([]))
    );
    assert_eq!(s.service.get(chats).await.as_array().unwrap().len(), 1);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_overview_says_what_the_project_is() {
    let env = Env::new();
    let file = env.root.join("projects/demo/project.yaml");
    let yaml = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("description: A shop.\n{yaml}")).unwrap();
    let service = env.start();
    service.post("/projects", json!({ "id": PROJECT })).await;
    let repeat = json!({
        "title": "Read the alerts", "orchestration": ORCHESTRATION,
        "every": "day", "hour": 9, "minute": 0,
    });
    service.post("/projects/demo/repeats", repeat).await;
    let view = service.get("/projects/demo/overview").await;
    assert_eq!(view["description"], "A shop.");
    assert_eq!(view["repos"][0]["branch"], "main", "{view}");
    assert_eq!(view["week"], json!([]));
    assert_eq!(view["next"]["title"], "Read the alerts");
    service.shutdown();
}
