//! What the human says about their points: good or to do again, dropped, in another order, later.
//! And the points of the journals written before all this.

use crate::common::puppet::Puppet;
use crate::common::*;
use crate::document_answers::heard;
use crate::documents::{Setup, start, update};
use crate::points::{add, id, points};
use crate::points_sending::{at, point, send, wait_state};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// A lead that has read one point.
async fn received(env: &Env) -> (Setup, Puppet, u64) {
    let s = start(env).await;
    let lead = s.puppets.wait("lead", 0).await;
    add(&s.service, &s.task, "Blue button", None).await;
    let first = id(&points(&s.service, &s.task).await[0]);
    assert_eq!(send(&s, &[first]).await.0, StatusCode::OK);
    wait_state(&s, first, "doing").await;
    (s, lead, first)
}

async fn say(s: &Setup, id: u64, what: &str, body: Value) -> (StatusCode, Value) {
    at(s, Method::POST, &format!("/{id}/{what}"), Some(body)).await
}

async fn done(lead: &Puppet, id: u64, note: &str) {
    let key = format!("task-points#{id}");
    lead.ok("update_item", update(&key, "done", note)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_redo_keeps_the_old_answer_and_starts_nobody() {
    let env = Env::new();
    let (s, lead, first) = received(&env).await;
    let (status, error) = say(&s, first, "judge", json!({ "good": true })).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "nothing_to_judge");

    done(&lead, first, "Painted in blue.").await;
    let answered = point(&s, first).await;
    assert_eq!(answered["state"], "to_check", "{answered}");
    assert_eq!(answered["rounds"].as_array().unwrap().len(), 1);
    let old = answered["rounds"][0]["answer"].clone();
    assert!(old.to_string().contains("Painted in blue."), "{answered}");

    let prompts = lead.prompts().len();
    let redo = json!({ "good": false, "note": "Too dark", "seen": "abc" });
    let (status, judged) = say(&s, first, "judge", redo).await;
    assert_eq!(status, StatusCode::OK, "{judged}");
    assert_eq!(judged["state"], "to_resume");
    assert_eq!(judged["rounds"][0]["answer"], old);
    assert_eq!(lead.prompts().len(), prompts, "nobody is told");

    assert_eq!(send(&s, &[first]).await.0, StatusCode::OK);
    wait_state(&s, first, "doing").await;
    let last = lead.prompts().pop().unwrap();
    for part in ["Blue button", "Too dark", "Painted in blue."] {
        assert!(last.contains(part), "{part:?} is not in {last}");
    }
    done(&lead, first, "Painted in light blue.").await;
    let again = wait_state(&s, first, "to_check").await;
    assert_eq!(again["rounds"].as_array().unwrap().len(), 2, "{again}");
    assert_eq!(again["rounds"][0]["answer"], old);
    assert_eq!(again["number"], 1);

    let (_, good) = say(&s, first, "judge", json!({ "good": true })).await;
    assert_eq!(good["state"], "good", "{good}");
    let (status, undone) = say(&s, first, "restore", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{undone}");
    assert_eq!(undone["state"], "to_check");
    let (status, error) = say(&s, first, "restore", json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "nothing_to_restore");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_dropped_point_stops_its_agent_and_comes_back() {
    let env = Env::new();
    let (s, lead, first) = received(&env).await;
    let (status, error) = say(&s, first, "drop", json!({ "reason": "Not needed" })).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    let dropped = point(&s, first).await;
    assert_eq!(dropped["state"], "dropped", "{dropped}");
    wait_for("the agent to know", || async {
        (heard(&lead, "dropped the point") == 1).then_some(())
    })
    .await;
    // Twice is once.
    say(&s, first, "drop", json!({})).await;
    assert_eq!(heard(&lead, "dropped the point"), 1);

    let (status, back) = say(&s, first, "restore", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{back}");
    assert_eq!(back["state"], "doing");
    wait_for("the agent to know", || async {
        (heard(&lead, "after all") == 1).then_some(())
    })
    .await;

    // One that nobody has is dropped in silence.
    add(&s.service, &s.task, "Bigger logo", None).await;
    let second = id(&points(&s.service, &s.task).await[1]);
    let prompts = lead.prompts().len();
    say(&s, second, "drop", json!({})).await;
    assert_eq!(point(&s, second).await["state"], "dropped");
    assert_eq!(send(&s, &[second]).await.0, StatusCode::CONFLICT);
    let (_, back) = say(&s, second, "restore", json!({})).await;
    assert_eq!(back["state"], "available");
    assert_eq!(lead.prompts().len(), prompts);
    let (status, error) = say(&s, 9999, "drop", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_orders_the_points_and_joins_a_place() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Points").await;
    let path = format!("/tasks/{task}/points");
    for text in ["One", "Two", "Three"] {
        add(&service, &task, text, None).await;
    }
    let ids: Vec<u64> = points(&service, &task).await.iter().map(id).collect();
    let order = format!("{path}/order");
    let body = json!({ "ids": [ids[2], ids[0]] });
    let (status, error) = service.call(Method::PUT, &order, Some(body)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    let now = service.get(&path).await;
    let names = |now: &Value| -> Vec<(String, u64)> {
        let all = now.as_array().unwrap().iter();
        all.map(|p| {
            let text = p["text"].as_str().unwrap().to_owned();
            (text, p["number"].as_u64().unwrap())
        })
        .collect()
    };
    let expected = [("Three", 3), ("One", 1), ("Two", 2)].map(|(t, n)| (t.to_owned(), n));
    assert_eq!(names(&now), expected);
    let body = json!({ "ids": [ids[0], ids[0]] });
    let (status, _) = service.call(Method::PUT, &order, Some(body)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let place = json!({
        "kind": "code", "repo": "app", "path": "src/main.rs", "side": "new",
        "lines": { "start": 12, "end": 14 }, "excerpt": "let a = 1;",
    });
    let body = json!({ "text": "Rename it", "place": place });
    let added = service.post(&path, body).await;
    assert_eq!(added["place"]["path"], "src/main.rs", "{added}");
    assert_eq!(added["number"], 4);

    // A number is never given twice.
    let one = format!("{path}/{}", added["id"]);
    service.call(Method::DELETE, &one, None).await;
    let next = service.post(&path, json!({ "text": "Next" })).await;
    assert_eq!(next["number"], 5, "{next}");

    // Only these routes change them.
    let document = format!("/tasks/{task}/documents/task-points");
    let item = format!("{document}/items/{}", ids[0]);
    for (method, path) in [(Method::PATCH, &item), (Method::DELETE, &document)] {
        let body = Some(json!({ "status": "done" }));
        let (status, answer) = service.call(method, path, body).await;
        assert!(status.is_client_error(), "{path}: {status} {answer}");
    }
    assert_eq!(names(&service.get(&path).await)[1].0, "One");
    service.shutdown();
}

/// The journal of a version that knew nothing of rounds nor places.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_journal_says_where_each_point_is() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Points").await;
    let run = service.run(&task).await;
    service.wait_for_status(&run, "waiting_review").await;
    service.crash();
    let journal = env.task_folder(&task).events();
    let text = std::fs::read_to_string(&journal).unwrap();
    let last: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    let first = last["seq"].as_u64().unwrap() + 1;
    let human = json!({ "by": "human" });
    let status = |item: u64, status: &str, by: &Value| {
        json!({
            "type": "item_updated", "document": "task-points", "item": item.to_string(),
            "status": status, "by": by,
        })
    };
    let added = |text: &str| json!({ "type": "point_added", "text": text, "review": false });
    let agent = json!({ "by": "agent", "execution": run, "agent": "fake-analyst-1" });
    let events = [
        added("Waits"),
        added("Sent"),
        added("Done"),
        added("Checked"),
        json!({
            "type": "points_submitted", "execution": run,
            "ids": [first + 1, first + 2, first + 3],
        }),
        status(first + 2, "done", &agent),
        status(first + 3, "done", &agent),
        status(first + 3, "verified", &human),
    ];
    let mut old = text.clone();
    for (seq, event) in (first..).zip(events) {
        let line = json!({ "v": 1, "seq": seq, "ts": last["ts"], "event": event });
        old.push_str(&format!("{line}\n"));
    }
    std::fs::write(&journal, old).unwrap();

    let service = env.start();
    // The run first goes on from where it was, up to its review.
    let now = wait_for("each point in its place", || async {
        let now = points(&service, &task).await;
        let states: Vec<&str> = now.iter().map(|p| p["state"].as_str().unwrap()).collect();
        (states == ["available", "to_resume", "to_check", "good"]).then_some(now)
    })
    .await;
    let numbers: Vec<u64> = now.iter().map(|p| p["number"].as_u64().unwrap()).collect();
    assert_eq!(numbers, [1, 2, 3, 4]);
    // They are commanded like the others.
    let path = format!("/tasks/{task}/points/{}/judge", first + 2);
    let body = json!({ "good": false, "note": "Not yet" });
    assert_eq!(service.post(&path, body).await["state"], "to_resume");
    service.shutdown();
}
