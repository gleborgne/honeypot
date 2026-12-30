//! What the human prepares alone: their points for themselves, and the review they write.

use crate::common::*;
use crate::document_answers::heard;
use crate::document_reactions::holding;
use crate::documents::{audit, start};
use crate::points::points;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const SECRET: &str = "ZANZIBAR-42";

fn review(revision: u64, message: &str) -> Value {
    json!({
        "revision": revision,
        "message": message,
        "comments": [{ "path": "src/main.rs", "text": format!("{message} too") }],
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_point_has_no_number_until_it_is_shared() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("Points").await;
    let path = format!("/tasks/{task}/private-points");
    assert_eq!(service.get(&path).await, json!([]));
    let place = json!({ "kind": "terminal", "excerpt": "error: no such file" });
    let one = service
        .post(&path, json!({ "text": "Look at it", "place": place }))
        .await;
    let two = service.post(&path, json!({ "text": "Later" })).await;
    let (one, two) = (one["id"].as_str().unwrap(), two["id"].as_str().unwrap());
    let edited = Some(json!({ "text": "Look at it again" }));
    let (status, edited) = service
        .call(Method::PUT, &format!("{path}/{one}"), edited)
        .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["place"], place);
    let (status, _) = service
        .call(Method::DELETE, &format!("{path}/{two}"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, error) = service
        .call(Method::DELETE, &format!("{path}/{two}"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
    assert_eq!(error["error"]["code"], "unknown_private_point");
    let empty = Some(json!({ "text": " " }));
    let (status, _) = service.call(Method::POST, &path, empty).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        points(&service, &task).await.is_empty(),
        "it counts nowhere"
    );

    // Shared from two devices at once: one point.
    let share = format!("{path}/{one}/share");
    let body = || Some(json!({}));
    let (first, second) = tokio::join!(
        service.call(Method::POST, &share, body()),
        service.call(Method::POST, &share, body()),
    );
    let made = [&first, &second].map(|(status, _)| status.is_success());
    assert_eq!(
        made.iter().filter(|m| **m).count(),
        1,
        "{first:?} {second:?}"
    );
    let shared = points(&service, &task).await;
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0]["text"], "Look at it again");
    assert_eq!(shared[0]["place"], place);
    assert_eq!(
        (&shared[0]["number"], &shared[0]["state"]),
        (&json!(1), &json!("available"))
    );
    assert_eq!(service.get(&path).await, json!([]));
    service.shutdown();
}

/// Changed on one device while another one shares it: the change is shared, or refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_is_never_lost_in_a_share() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("Points").await;
    let path = format!("/tasks/{task}/private-points");
    for turn in 0..40 {
        let one = service.post(&path, json!({ "text": "Before" })).await;
        let one = format!("{path}/{}", one["id"].as_str().unwrap());
        let share = format!("{one}/share");
        let after = format!("After {turn}");
        let (shared, changed) = tokio::join!(
            service.call(Method::POST, &share, Some(json!({}))),
            service.call(Method::PUT, &one, Some(json!({ "text": after }))),
        );
        assert_eq!(shared.0, StatusCode::CREATED, "{}", shared.1);
        let expected = match changed.0 {
            StatusCode::OK => after.as_str(),
            _ => "Before",
        };
        assert_eq!(shared.1["text"], expected, "{turn}: {}", changed.1);
    }
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_draft_is_not_written_over_by_another_device() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("Points").await;
    let path = format!("/tasks/{task}/review-draft");
    assert_eq!(service.get(&path).await["revision"], 0);
    let put = |body: Value| service.call(Method::PUT, &path, Some(body));
    let (status, first) = put(review(0, "First")).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["revision"], 1);

    let (status, error) = put(review(0, "Second")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "draft_changed");
    assert_eq!(error["error"]["draft"]["message"], "First", "{error}");
    assert_eq!(service.get(&path).await["message"], "First");
    assert_eq!(put(review(1, "Second")).await.0, StatusCode::OK);

    service.crash();
    let service = env.start();
    assert_eq!(service.get(&path).await["message"], "Second");
    let stale = format!("{path}?revision=1");
    let (status, _) = service.call(Method::DELETE, &stale, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let read = format!("{path}?revision=2");
    let (status, empty) = service.call(Method::DELETE, &read, None).await;
    assert_eq!(status, StatusCode::OK, "{empty}");
    assert_eq!(
        (&empty["message"], &empty["revision"]),
        (&json!(""), &json!(3))
    );
    let long = review(3, &"a".repeat(20_001));
    let (status, error) = service.call(Method::PUT, &path, Some(long)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
    assert_eq!(error["error"]["code"], "draft_too_long");

    // They go with the task.
    let folder = env.task_folder(&task);
    assert!(folder.private_dir().is_dir());
    let gone = format!("/projects/{PROJECT}/tasks/{task}");
    let (status, _) = service.call(Method::DELETE, &gone, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!folder.private_dir().exists());
    service.shutdown();
}

/// Neither an agent, whatever it asks, nor the concierge, nor a prompt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_draft_never_reaches_an_agent() {
    let env = Env::no_repo();
    let concierge =
        "name: concierge\nharness: fake\ntools:\n  allow: []\ninstructions: Write the digest.\n";
    std::fs::write(env.root.join("agents/concierge.yaml"), concierge).unwrap();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;
    let private = format!("/tasks/{}/private-points", s.task);
    let made = s.service.post(&private, json!({ "text": SECRET })).await;
    let draft = format!("/tasks/{}/review-draft", s.task);
    let (status, _) = s
        .service
        .call(Method::PUT, &draft, Some(review(0, SECRET)))
        .await;
    assert_eq!(status, StatusCode::OK);
    // A point of the task, for the tools to have something to say.
    let shared = json!({ "text": "Blue button" });
    let shared = s
        .service
        .post(&format!("/tasks/{}/points", s.task), shared)
        .await;
    let send = format!("/tasks/{}/points/send", s.task);
    s.service
        .post(&send, json!({ "ids": [shared["id"]] }))
        .await;

    let mut seen = Vec::new();
    for (tool, arguments) in [
        ("read_document", json!({})),
        ("read_document", json!({ "name": "task-points" })),
        ("read_document", json!({ "name": "private-points" })),
        ("read_document", json!({ "name": "private/points.json" })),
        (
            "read_document",
            json!({ "name": "task-points", "item": made["id"] }),
        ),
        ("read_notes", json!({})),
        ("read_messages", json!({})),
        ("list_agents", json!({})),
    ] {
        let (_, text) = lead.tool(tool, arguments).await;
        seen.push(text);
    }
    // The concierge of the whole app, then the one of the task.
    let asked = Some(json!({}));
    let digest = s.service.call(Method::POST, "/concierge/digest", asked);
    digest.await;
    let app = s.puppets.wait("concierge", 0).await;
    let task = json!({ "project": PROJECT, "task": s.task });
    for (tool, arguments) in [("task_digest", task), ("overview", json!({}))] {
        seen.push(app.tool(tool, arguments).await.1);
    }
    app.ok("post_note", json!({ "kind": "digest", "text": "Fine." }))
        .await;
    app.end_turn();
    // It attends to the tasks with a team.
    let child = json!({ "profile": "fake-analyst", "task": "Fix it.", "items": ["audit#F1"] });
    lead.ok("spawn_agent", child).await;
    s.puppets.wait("fake-analyst", 0).await;
    let path = format!("/tasks/{}/messages", s.task);
    s.service
        .post(&path, json!({ "text": "Where are we?" }))
        .await;
    let ours = s.puppets.wait("concierge", 1).await;
    assert_eq!(heard(&ours, "Where are we?"), 1, "{:?}", ours.prompts());
    let document = json!({ "name": "task-points" });
    seen.push(ours.tool("read_document", document).await.1);
    s.service
        .post(&format!("/executions/{}/cancel", s.run), json!({}))
        .await;
    s.service.wait_for_status(&s.run, "cancelled").await;
    let path = format!("/projects/{PROJECT}/tasks/{}/executions", s.task);
    s.service
        .post(&path, json!({ "orchestration": "team" }))
        .await;
    s.puppets.wait("lead", 1).await;
    seen.extend(s.puppets.all_prompts());
    for path in [
        format!("/tasks/{}", s.task),
        format!("/tasks/{}/points", s.task),
        format!("/tasks/{}/thread", s.task),
        format!("/executions/{}/events", s.run),
        s.documents.clone(),
    ] {
        seen.push(s.service.get(&path).await.to_string());
    }
    for text in &seen {
        assert!(!text.contains(SECRET), "{text}");
    }

    // On the disk: their two files, and nothing else.
    s.service.shutdown();
    let mut found = Vec::new();
    holding(env.tmp.path(), SECRET, &mut found);
    found.sort();
    assert_eq!(found, ["points.json", "review.json"]);
}
