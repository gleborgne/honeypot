//! What the human does with a passage of a document, the version they read, and what they note
//! for themselves.

use std::path::Path;

use crate::common::*;
use crate::documents::{Setup, audit, start};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const QUOTE: &str = "An index is missing.";
const SECRET: &str = "zebra-quartz-7041";

async fn react(s: &Setup, body: Value) -> (StatusCode, Value) {
    let path = format!("{}/audit/reactions", s.documents);
    s.service.call(Method::POST, &path, Some(body)).await
}

async fn reacted(s: &Setup, kind: &str, text: Option<&str>) -> Value {
    let body = json!({ "kind": kind, "version": 1, "quote": QUOTE, "text": text });
    let (status, answer) = react(s, body).await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");
    answer
}

async fn undo(s: &Setup, made: &Value) -> (StatusCode, Value) {
    let path = format!("/tasks/{}/reactions/undo", s.task);
    s.service
        .call(Method::POST, &path, Some(made.clone()))
        .await
}

async fn notes(s: &Setup) -> Vec<Value> {
    let path = format!("/tasks/{}/private-notes", s.task);
    let notes = s.service.get(&path);
    notes.await.as_array().unwrap().clone()
}

/// The files under `dir` that hold `words`.
pub fn holding(dir: &Path, words: &str, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            holding(&path, words, found);
        } else if std::fs::read(&path)
            .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(words))
        {
            let name = path.file_name().unwrap();
            found.push(name.to_string_lossy().into_owned());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_reaction_makes_one_thing_and_takes_it_back() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;

    for wrong in [
        json!({ "kind": "note", "version": 1, "quote": " " }),
        json!({ "kind": "ask", "version": 1, "quote": QUOTE }),
        json!({ "kind": "note", "version": 1, "quote": "x".repeat(2001) }),
    ] {
        let (status, error) = react(&s, wrong).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
        assert_eq!(error["error"]["code"], "invalid_reaction");
    }
    let old = json!({ "kind": "note", "version": 7, "quote": QUOTE });
    assert_eq!(react(&s, old).await.0, StatusCode::NOT_FOUND);

    // The author gets the question at once, with the passage.
    let asked = reacted(&s, "ask", Some("Which table?")).await;
    assert_eq!(asked["to"]["agent"], "lead-1", "{asked}");
    assert_eq!(asked["made"]["kind"], "message");
    let prompt = wait_for("the question", || async {
        let prompts = lead.prompts();
        prompts.iter().find(|p| p.contains("Which table?")).cloned()
    })
    .await;
    assert!(prompt.contains(&format!("> {QUOTE}")), "{prompt}");
    assert_eq!(asked["can_undo"], false, "{asked}");
    assert_eq!(undo(&s, &asked["made"]).await.0, StatusCode::CONFLICT);

    // A point for the review, and one to follow.
    let review = reacted(&s, "review", None).await;
    let point = reacted(&s, "point", Some("Add the index")).await;
    assert_eq!(
        (&review["number"], &point["number"]),
        (&json!(1), &json!(2))
    );
    let points = || async { s.service.get(&format!("/tasks/{}", s.task)).await["points"].clone() };
    let now = points().await;
    assert_eq!(now[0]["review"], true, "{now}");
    // It leaves with the next corrections, without being chosen again.
    assert_eq!(now[0]["promised"], "review", "{now}");
    assert_eq!(now[1].get("promised"), None, "{now}");
    assert_eq!(now[1]["text"], "Add the index", "{now}");
    let place = &now[1]["place"];
    assert_eq!(place["kind"], "document", "{place}");
    assert_eq!(
        (&place["name"], &place["version"]),
        (&json!("audit"), &json!(1))
    );
    assert_eq!(place["excerpt"], QUOTE);
    let (status, error) = undo(&s, &review["made"]).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    let now = points().await;
    // The one after it keeps its number.
    assert_eq!(now.as_array().unwrap().len(), 1, "{now}");
    assert_eq!(now[0]["number"], 2, "{now}");
    assert_eq!(undo(&s, &point["made"]).await.0, StatusCode::NO_CONTENT);
    assert_eq!(points().await, json!([]));
    assert!(undo(&s, &review["made"]).await.0.is_client_error());

    let note = reacted(&s, "note", Some("Ask the team")).await;
    let kept = notes(&s).await;
    assert_eq!(kept[0]["text"], "Ask the team");
    assert_eq!(kept[0]["document"], "audit");
    assert_eq!(kept[0]["quote"], QUOTE);
    assert_eq!(undo(&s, &note["made"]).await.0, StatusCode::NO_CONTENT);
    assert!(notes(&s).await.is_empty());
    assert_eq!(undo(&s, &note["made"]).await.0, StatusCode::NOT_FOUND);
    s.service.shutdown();
}

/// A private note is in one file only, that no journal, prompt, tool or concierge reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_note_never_reaches_an_agent() {
    let env = Env::no_repo();
    let concierge =
        "name: concierge\nharness: fake\ntools:\n  allow: []\ninstructions: Write the digest.\n";
    std::fs::write(env.root.join("agents/concierge.yaml"), concierge).unwrap();
    let mut s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;
    let mut events = Vec::new();
    reacted(&s, "note", Some(SECRET)).await;
    let id = notes(&s).await[0]["id"].as_str().unwrap().to_owned();

    // Whatever the agents can ask.
    for (tool, arguments) in [
        ("read_document", json!({ "name": "audit" })),
        ("read_notes", json!({})),
        ("read_messages", json!({})),
        ("list_agents", json!({})),
    ] {
        let (_, text) = lead.tool(tool, arguments).await;
        events.push(text);
    }
    // The concierge of the whole app. Asked for: the one of the day only comes after its hour.
    let asked = Some(json!({}));
    let digest = s.service.call(Method::POST, "/concierge/digest", asked);
    digest.await;
    let task = json!({ "project": PROJECT, "task": s.task });
    let app = s.puppets.wait("concierge", 0).await;
    events.push(app.tool("task_digest", task).await.1);
    app.ok("post_note", json!({ "kind": "digest", "text": "Fine." }))
        .await;
    app.end_turn();
    // An agent that starts gets the documents and the points.
    let child = json!({ "profile": "fake-analyst", "task": "Fix it.", "items": ["audit#F1"] });
    let spawned = lead.ok("spawn_agent", child).await;
    let analyst = s.puppets.wait("fake-analyst", 0).await;
    // Two agents are a team: the concierge of the task reads what the human writes.
    let path = format!("/tasks/{}/messages", s.task);
    s.service
        .post(&path, json!({ "text": "Where are we?" }))
        .await;
    let ours = s.puppets.wait("concierge", 1).await;
    let document = json!({ "name": "audit" });
    events.push(ours.tool("read_document", document).await.1);
    events.extend(ours.prompts());
    ours.ok("reply", json!({ "text": "One index left." })).await;
    ours.end_turn();
    // An item left `doing` would open another turn.
    let fixed = json!({ "item": "audit#F1", "status": "done", "note": "Index added." });
    analyst.ok("update_item", fixed).await;
    analyst.end_turn();
    let child = json!({ "agent_id": spawned["agent_id"] });
    lead.ok("wait_agent", child).await;
    lead.ok("complete_step", json!({ "summary": "All good." }))
        .await;
    lead.end_turn();
    let run = s.run.clone();
    s.service.wait_for_status(&run, "succeeded").await;
    let path = format!("/projects/{PROJECT}/tasks/{}/executions", s.task);
    s.service
        .post(&path, json!({ "orchestration": "team" }))
        .await;
    let next = s.puppets.wait("lead", 1).await;
    for prompt in s.puppets.all_prompts() {
        events.push(prompt);
    }
    events.extend(next.prompts());
    for path in [
        format!("/tasks/{}", s.task),
        format!("/tasks/{}/thread", s.task),
        format!("/tasks/{}/result", s.task),
        format!("/executions/{run}/events"),
        s.documents.clone(),
    ] {
        events.push(s.service.get(&path).await.to_string());
    }
    for text in &events {
        assert!(!text.contains(SECRET), "{text}");
    }

    // On the disk too: its own file, and nothing else.
    s.service.shutdown();
    let mut found = Vec::new();
    holding(env.tmp.path(), SECRET, &mut found);
    assert_eq!(found, ["private-notes.json"]);

    // Kept after a restart, until the human deletes it.
    s.service = env.start();
    assert_eq!(notes(&s).await.len(), 1);
    let path = format!("/tasks/{}/private-notes/{id}", s.task);
    let (status, _) = s.service.call(Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(notes(&s).await.is_empty());
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_read_never_goes_back() {
    let env = Env::new();
    let mut s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;
    let mut second = audit();
    second["content"] = json!("# Audit\n\n## F1 - Slow query\n\nAdd it.\n");
    second["summary"] = json!("One problem.");
    lead.ok("publish_document", second).await;

    let document = format!("{}/audit", s.documents);
    let versions = s.service.get(&format!("{document}/versions")).await;
    assert_eq!(versions[0]["version"], 2, "{versions}");
    assert_eq!(versions[0]["summary"], "One problem.");
    assert_eq!(versions[1]["summary"], "Two problems.");
    assert_eq!(versions[1]["execution"], s.run.as_str());
    assert_eq!(versions[1]["step"], "build");
    // A version whose code was slow to read has no mark: never both, even on a busy machine.
    let marked = |at: usize| versions[at]["code"].is_string();
    assert!(marked(0) || marked(1), "{versions}");

    assert_eq!(s.service.get(&document).await["read_version"], Value::Null);
    let read = format!("{document}/read");
    for (version, expected) in [
        (1, StatusCode::NO_CONTENT),
        (2, StatusCode::NO_CONTENT),
        (1, StatusCode::NO_CONTENT),
        (3, StatusCode::NOT_FOUND),
        (0, StatusCode::NOT_FOUND),
    ] {
        let body = Some(json!({ "version": version }));
        let (status, error) = s.service.call(Method::POST, &read, body).await;
        assert_eq!(status, expected, "{version}: {error}");
    }
    assert_eq!(s.service.get(&document).await["read_version"], 2);
    s.service.shutdown();
    s.service = env.start();
    let result = s.service.get(&format!("/tasks/{}/result", s.task)).await;
    assert_eq!(result["read_version"], 2, "{result}");
    s.service.shutdown();
}
