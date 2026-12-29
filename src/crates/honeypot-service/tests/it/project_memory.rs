//! What a project remembers: agents propose, the user keeps, the next agents read.

use crate::common::*;
use crate::documents::start_with;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const MEMORY: &str = "/projects/demo/memory";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_proposes_the_user_keeps_and_the_next_agent_reads() {
    let env = Env::new();
    let s = start_with(&env, "agent:lead").await;
    let lead = s.puppets.wait("lead", 0).await;
    assert!(!lead.prompts()[0].contains("Memory of the project"));
    let fact = |text: &str| json!({ "fact": text });
    let said = lead
        .ok("propose_memory", fact("The build needs its own folder."))
        .await;
    assert_eq!(said["state"], "waiting");
    let again = lead
        .ok("propose_memory", fact("the build needs its own folder"))
        .await;
    assert_eq!(again["state"], "waiting");
    lead.ok("propose_memory", fact("Tabs, not spaces.")).await;
    lead.refused("propose_memory", fact("  ")).await;
    lead.refused("propose_memory", fact(&"x".repeat(501))).await;

    let memory = s.service.get(MEMORY).await;
    let waiting = memory["proposals"].as_array().unwrap();
    assert_eq!(waiting.len(), 2, "{memory}");
    assert_eq!(waiting[0]["author"], "lead");
    assert_eq!(waiting[0]["task_title"], "Speed up the site");
    assert_eq!(
        memory["facts"],
        json!([]),
        "nothing is kept without the user"
    );
    let nothing = lead.ok("search_memory", json!({})).await;
    assert_eq!(nothing["facts"], json!([]));

    let id = |n: usize| waiting[n]["id"].as_str().unwrap().to_owned();
    let of = |id: String, what: &str| format!("{MEMORY}/proposals/{id}/{what}");
    s.service.post(&of(id(0), "keep"), json!({})).await;
    s.service
        .call(Method::POST, &of(id(1), "refuse"), None)
        .await;
    let refused = lead.ok("propose_memory", fact("Tabs, not spaces.")).await;
    assert_eq!(refused["state"], "refused_by_the_user");
    let kept = lead
        .ok("propose_memory", fact("The build needs its own folder."))
        .await;
    assert_eq!(kept["state"], "already_kept");
    let found = lead.ok("search_memory", json!({ "query": "BUILD" })).await;
    assert_eq!(found["facts"], json!(["The build needs its own folder."]));

    s.service
        .call(Method::POST, &of(id(1), "restore"), None)
        .await;
    let memory = s.service.get(MEMORY).await;
    assert_eq!(memory["proposals"].as_array().unwrap().len(), 1);
    assert_eq!(memory["facts"][0]["author"], "lead");

    let file = format!("{MEMORY}/files?name=charter.md");
    s.service.post(&file, json!("blue")).await;
    let (status, _) = s
        .service
        .call(Method::POST, &file, Some(json!("red")))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let task = s.service.new_task("Another task").await;
    let runs = format!("/projects/{PROJECT}/tasks/{task}/executions");
    s.service
        .post(&runs, json!({ "orchestration": "agent:lead" }))
        .await;
    let next = s.puppets.wait("lead", 1).await;
    let prompt = &next.prompts()[0];
    assert!(
        prompt.contains("- The build needs its own folder."),
        "{prompt}"
    );
    assert!(prompt.contains("`charter.md`") && !prompt.contains("Tabs, not"));
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_user_writes_changes_and_deletes_a_fact() {
    let env = Env::new();
    let service = env.start();
    service.new_task("A task").await;
    let facts = format!("{MEMORY}/facts");
    let made = service
        .post(&facts, json!({ "text": "No database." }))
        .await;
    let one = format!("{facts}/{}", made["id"].as_str().unwrap());
    let put = |text: &str| Some(json!({ "text": text }));
    let (status, edited) = service.call(Method::PUT, &one, put("Files only.")).await;
    assert_eq!(
        (status, &edited["text"]),
        (StatusCode::OK, &json!("Files only."))
    );
    let (status, error) = service.call(Method::PUT, &one, put(" ")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
    let (status, _) = service.call(Method::DELETE, &one, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _): (_, Value) = service.call(Method::DELETE, &one, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = service
        .call(Method::GET, "/projects/nope/memory", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    service.shutdown();
}
