//! A conversation the human opens with one more agent, beside the work of the task.

use crate::common::puppet::Puppet;
use crate::common::*;
use crate::documents::{Setup, start};
use crate::points::{add, points};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const WORDS: &str = "Explain the cache to me.";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn adding_an_agent_to_a_closed_task_reopens_it_only_on_success() {
    let env = Env::new();
    let s = start(&env).await;
    let task = s.service.new_task("Start from closed").await;
    let path = format!("/projects/{PROJECT}/tasks/{task}");
    s.service.post(&format!("{path}/close"), json!({})).await;
    add(&s.service, &task, "Keep this point", None).await;
    let url = format!("{path}/executions");
    for text in ["  ", WORDS] {
        assert!(s.service.get(&path).await["closed_at"].is_string());
        let body = json!({"orchestration":"agent:fake-analyst","chat":text});
        let (status, reply) = s.service.call(Method::POST, &url, Some(body)).await;
        assert_eq!(status.is_success(), text == WORDS, "{reply}");
    }
    assert!(s.service.get(&path).await["closed_at"].is_null());
    let agent = s.puppets.wait("fake-analyst", 0).await;
    assert!(agent.prompts()[0].contains(WORDS));
    s.service.shutdown();
}

async fn open(s: &Setup, body: Value) -> (StatusCode, Value) {
    let path = format!("/projects/{PROJECT}/tasks/{}/executions", s.task);
    s.service.call(Method::POST, &path, Some(body)).await
}

async fn said(s: &Setup, run: &str) -> Vec<Value> {
    let events = s.service.get(&format!("/executions/{run}/events")).await;
    let all = events.as_array().or(events["events"].as_array()).unwrap();
    all.iter()
        .filter(|e| e.to_string().contains("\"human_message\""))
        .cloned()
        .collect()
}

async fn agent_of(s: &Setup, run: &str) -> String {
    let message = said(s, run).await.remove(0);
    let agent = message["agent"]
        .as_str()
        .or(message["event"]["agent"].as_str());
    agent.unwrap_or_else(|| panic!("{message}")).to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_agent_answers_the_human_from_the_work_as_it_is() {
    let env = Env::new();
    let s = start(&env).await;
    let lead: Puppet = s.puppets.wait("lead", 0).await;
    std::fs::write(env.worktree_of(&s.run).join("draft.txt"), "not committed").unwrap();
    add(&s.service, &s.task, "A point that waits", None).await;

    let (status, run) = open(
        &s,
        json!({ "orchestration": "agent:fake-analyst", "chat": format!("  {WORDS}\n") }),
    )
    .await;
    assert!(status.is_success(), "{status} {run}");
    let run = run["id"].as_str().unwrap();
    let agent = s.puppets.wait("fake-analyst", 0).await;

    // Its first words are those of the human, the task comes as context.
    let prompt = agent.prompts().remove(0);
    assert!(prompt.contains(WORDS), "{prompt}");
    assert!(!prompt.contains("A point that waits"), "{prompt}");
    let statement = std::fs::read_to_string(env.worktree_of(run).join("draft.txt"));
    assert_eq!(statement.unwrap(), "not committed");

    // The human reads what they said in the conversation, once.
    let messages = wait_for("the first words", || async {
        let messages = said(&s, run).await;
        (!messages.is_empty()).then_some(messages)
    })
    .await;
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].to_string().contains(WORDS));

    // A second message after its answer goes on with the same conversation.
    agent.answers("The cache keeps the pages.");
    agent.end_turn();
    let path = format!("/tasks/{}/messages", s.task);
    let lane = agent_of(&s, run).await;
    let body = json!({ "text": "And the images?", "to": { "execution": run, "agent": lane } });
    wait_for("the end of the first answer", || async {
        let state = s.service.get(&format!("/executions/{run}")).await;
        (state["status"] != "running").then_some(())
    })
    .await;
    let (status, error) = s.service.call(Method::POST, &path, Some(body)).await;
    assert!(status.is_success(), "{status} {error}");
    wait_for("the second message", || async {
        let all = s.puppets.all_prompts();
        all.iter()
            .any(|p| p.contains("And the images?"))
            .then_some(())
    })
    .await;
    assert_eq!(said(&s, run).await.len(), 2);

    // The point still waits, and the lead still works.
    assert_eq!(points(&s.service, &s.task).await[0]["state"], "available");
    lead.ok("list_agents", json!({})).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_conversation_is_with_one_agent_and_starts_with_words() {
    let env = Env::new();
    let s = start(&env).await;
    let (status, error) = open(&s, json!({ "orchestration": "team", "chat": WORDS })).await;
    assert!(status.is_client_error());
    assert!(error.to_string().contains("chat_of_recipe"), "{error}");
    let (status, error) = open(
        &s,
        json!({ "orchestration": "agent:fake-analyst", "chat": "  " }),
    )
    .await;
    assert!(status.is_client_error());
    assert!(error.to_string().contains("empty_message"), "{error}");
}
