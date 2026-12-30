//! Points given to an agent at work: once or not at all, in their last words, whatever happens in
//! between.

use std::time::Duration;

use crate::common::puppet::Puppet;
use crate::common::*;
use crate::document_answers::{again, heard};
use crate::documents::{Setup, start};
use crate::points::{add, cut, id, is_sent, points};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// A lead at work, whose harness takes nothing before the end of its turn, and two points.
async fn queued(env: &Env) -> (Setup, Puppet, u64, u64) {
    let s = start(env).await;
    s.puppets.queue_messages();
    let lead = s.puppets.wait("lead", 0).await;
    add(&s.service, &s.task, "Blue button", None).await;
    add(&s.service, &s.task, "Bigger logo", None).await;
    let now = points(&s.service, &s.task).await;
    let (first, second) = (id(&now[0]), id(&now[1]));
    (s, lead, first, second)
}

pub async fn at(s: &Setup, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    let path = format!("/tasks/{}/points{path}", s.task);
    s.service.call(method, &path, body).await
}

pub async fn send(s: &Setup, ids: &[u64]) -> (StatusCode, Value) {
    at(s, Method::POST, "/send", Some(json!({ "ids": ids }))).await
}

pub async fn point(s: &Setup, id: u64) -> Value {
    let all = points(&s.service, &s.task).await;
    let found = all.iter().find(|p| p["id"] == id).cloned();
    found.unwrap_or_else(|| panic!("no point {id} in {all:?}"))
}

pub async fn wait_state(s: &Setup, id: u64, state: &str) -> Value {
    wait_for(&format!("point {id} {state}"), || async {
        let point = point(s, id).await;
        (point["state"] == state).then_some(point)
    })
    .await
}

async fn finish(s: &Setup, lead: &Puppet) {
    lead.ok("complete_step", json!({ "summary": "All good." }))
        .await;
    lead.end_turn();
    s.service.wait_for_status(&s.run, "succeeded").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_point_sent_is_received_once_in_its_last_words() {
    let env = Env::no_repo();
    let (s, lead, first, second) = queued(&env).await;
    let (_, route) = at(&s, Method::GET, "/route", None).await;
    assert_eq!(route["when"], "end_of_turn", "{route}");
    assert_eq!(route["to"]["execution"], s.run.as_str());
    assert_eq!(route["to"]["agent"], "lead-1");
    assert!(route["to"]["label"].is_string(), "{route}");

    let (status, sent) = send(&s, &[first, second]).await;
    assert_eq!((status, &sent), (StatusCode::OK, &route), "{sent}");
    assert_eq!(point(&s, first).await["state"], "sent");
    // Not before it has it: its list says nothing of it.
    let list = json!({ "name": "task-points" });
    lead.refused("read_document", list.clone()).await;

    // Changed, and taken away, before the reception.
    let one = format!("/{first}");
    let change = json!({ "text": "Green button" });
    let (status, body) = at(&s, Method::PATCH, &one, Some(change)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (&body["state"], &body["number"]),
        (&json!("sent"), &json!(1))
    );
    let (status, body) = at(&s, Method::DELETE, &format!("/{second}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(points(&s.service, &s.task).await.len(), 1);
    lead.end_turn();
    wait_state(&s, first, "doing").await;
    assert_eq!(heard(&lead, "Green button"), 1, "{:?}", lead.prompts());
    assert_eq!(heard(&lead, "Blue button"), 0);
    assert_eq!(heard(&lead, "Bigger logo"), 0);

    // Too late now, but it can be dropped.
    let change = json!({ "text": "Red button" });
    for (method, body) in [(Method::PATCH, Some(change)), (Method::DELETE, None)] {
        let (status, error) = at(&s, method, &one, body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{error}");
        assert_eq!(error["error"]["code"], "point_received");
    }
    assert_eq!(point(&s, first).await["text"], "Green button");
    let read = lead.ok("read_document", list).await.to_string();
    assert!(
        read.contains("Green button") && !read.contains("logo"),
        "{read}"
    );

    // The one taken away comes back, and leaves on its own, with the number it had.
    let (status, back) = at(&s, Method::POST, &format!("/{second}/restore"), None).await;
    assert_eq!(status, StatusCode::OK, "{back}");
    assert_eq!(
        (&back["state"], &back["number"]),
        (&json!("available"), &json!(2))
    );
    assert_eq!(send(&s, &[second]).await.0, StatusCode::OK);
    lead.end_turn();
    wait_state(&s, second, "doing").await;
    assert_eq!(heard(&lead, "Bigger logo"), 1);
    assert_eq!(heard(&lead, "Green button"), 1);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_that_carries_points_follows_them() {
    let env = Env::no_repo();
    let (s, lead, first, second) = queued(&env).await;
    send(&s, &[first, second]).await;
    let (status, error) = at(&s, Method::POST, &format!("/{first}/take-back"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    assert_eq!(point(&s, first).await["state"], "available");
    assert_eq!(point(&s, second).await["state"], "sent");

    // Its words are those of the points; it can only be removed as a whole.
    let message = point(&s, second).await["rounds"][0]["message"].clone();
    let path = format!(
        "/executions/{}/sessions/lead-1/messages/{}",
        s.run,
        message.as_str().unwrap()
    );
    let body = Some(json!({ "text": "Something else" }));
    let (status, error) = s.service.call(Method::PATCH, &path, body).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "points_message");
    let (status, error) = s.service.call(Method::DELETE, &path, None).await;
    assert!(status.is_success(), "{error}");
    wait_state(&s, second, "available").await;
    lead.end_turn();
    finish(&s, &lead).await;
    assert_eq!(heard(&lead, "Bigger logo") + heard(&lead, "Blue button"), 0);
    s.service.shutdown();
}

/// For a moment the disk refuses the journal of the run: nobody knows whether the agent has the
/// message, so the point is not given back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_journal_that_cannot_be_read_never_frees_a_point() {
    let env = Env::no_repo();
    let (s, lead, first, second) = queued(&env).await;
    send(&s, &[first]).await;
    let journal = env.folder_of(&s.run).run_events(&s.run.as_str().into());
    let aside = journal.with_extension("aside");
    std::fs::rename(&journal, &aside).unwrap();
    std::fs::create_dir(&journal).unwrap();

    // Any command looks at what is on its way.
    let order = json!({ "ids": [second, first] });
    let (status, error) = at(&s, Method::PUT, "/order", Some(order)).await;
    assert!(status.is_success(), "{error}");
    assert_eq!(point(&s, first).await["state"], "sent");
    let (status, error) = send(&s, &[first]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "stale_points");

    std::fs::remove_dir(&journal).unwrap();
    std::fs::rename(&aside, &journal).unwrap();
    lead.end_turn();
    wait_state(&s, first, "doing").await;
    assert_eq!(heard(&lead, "Blue button"), 1, "{:?}", lead.prompts());
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_sendings_at_once_give_the_point_once() {
    let env = Env::no_repo();
    let (s, lead, first, second) = queued(&env).await;
    let (one, two, turned) = ([first], [first, second], [second, first]);
    let answers = tokio::join!(
        send(&s, &one),
        send(&s, &two),
        send(&s, &one),
        send(&s, &turned),
    );
    let answers = [answers.0, answers.1, answers.2, answers.3];
    let sent = answers.iter().filter(|(status, _)| status.is_success());
    assert_eq!(sent.count(), 1, "{answers:?}");
    for (status, error) in answers.iter().filter(|(status, _)| !status.is_success()) {
        assert_eq!(*status, StatusCode::CONFLICT, "{error}");
        assert_eq!(error["error"]["code"], "stale_points");
    }
    lead.end_turn();
    wait_state(&s, first, "doing").await;
    assert_eq!(heard(&lead, "Blue button"), 1, "{:?}", lead.prompts());
    s.service.shutdown();
}

/// Whatever the order, the agent has the point or the human still has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_that_ends_at_the_same_moment_loses_no_point() {
    for wait in [0, 2, 10, 40] {
        let env = Env::no_repo();
        let (s, lead, first, _) = queued(&env).await;
        lead.ok("complete_step", json!({ "summary": "All good." }))
            .await;
        let one = [first];
        let (sent, ()) = tokio::join!(send(&s, &one), async {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            lead.end_turn();
        });
        // It opens another turn when it got the message.
        if !sent.0.is_success() {
            assert_eq!(sent.1["error"]["code"], "nobody_at_work", "{sent:?}");
        }
        let settled = wait_for("the point somewhere", || async {
            let point = point(&s, first).await;
            (point["state"] != "sent").then_some(point)
        })
        .await;
        let times = heard(&lead, "Blue button");
        match settled["state"].as_str().unwrap() {
            "available" => {
                assert_eq!(times, 0, "{settled}");
                // It was on its way: it leaves at the next occasion.
                let promised = &settled["promised"];
                assert_eq!(promised == "next_batch", sent.0.is_success(), "{settled}");
            }
            "doing" | "to_resume" => assert_eq!(times, 1, "{settled}"),
            other => panic!("{other}: {settled}"),
        }
        s.service.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_an_agent_never_read_leaves_with_the_next_launch() {
    let env = Env::no_repo();
    let (s, lead, first, second) = queued(&env).await;
    send(&s, &[first]).await;
    let path = format!("/executions/{}/cancel", s.run);
    s.service.post(&path, json!({})).await;
    // It is back, then promised: two lines of the journal.
    wait_for("the point leaves next time", || async {
        let back = point(&s, first).await;
        (back["state"] == "available" && back["promised"] == "next_batch").then_some(())
    })
    .await;
    assert_eq!(point(&s, second).await["promised"], Value::Null);
    let (_, route) = at(&s, Method::GET, "/route", None).await;
    assert_eq!(route, Value::Null);
    let (status, error) = send(&s, &[first]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "nobody_at_work");

    let path = format!("/projects/{PROJECT}/tasks/{}/executions", s.task);
    s.service
        .post(&path, json!({ "orchestration": "team" }))
        .await;
    let next = s.puppets.wait("lead", 1).await;
    assert_eq!(heard(&lead, "Blue button"), 0);
    assert_eq!(heard(&next, "Blue button"), 1, "{:?}", next.prompts());
    assert_eq!(heard(&next, "Bigger logo"), 0);
    wait_state(&s, first, "doing").await;
    s.service.shutdown();
}

/// The service dies after the message was left and before the task knows it: the run says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_during_the_sending_never_sends_twice() {
    let env = Env::no_repo();
    let (mut s, _, first, _) = queued(&env).await;
    send(&s, &[first]).await;
    s.service.crash();
    cut(&env.task_folder(&s.task).events(), is_sent);

    s.service = again(&env, &s.puppets);
    assert_eq!(point(&s, first).await["state"], "sent");
    let (status, error) = send(&s, &[first]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    // Changed while nobody works.
    let one = format!("/{first}");
    let change = json!({ "text": "Green button" });
    let (status, body) = at(&s, Method::PATCH, &one, Some(change)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let path = format!("/executions/{}/resume", s.run);
    s.service.post(&path, json!({})).await;
    let lead = s.puppets.wait("lead", 1).await;
    // Either its message is still there, or the change took it back for the next occasion.
    lead.end_turn();
    let now = wait_for("the point somewhere", || async {
        let point = point(&s, first).await;
        (point["state"] != "sent").then_some(point)
    })
    .await;
    if now["state"] == "available" {
        assert_eq!(now["promised"], "next_batch", "{now}");
        assert_eq!(send(&s, &[first]).await.0, StatusCode::OK);
        lead.end_turn();
    }
    wait_state(&s, first, "doing").await;
    let all = s.puppets.all_prompts();
    let count = |words: &str| all.iter().filter(|p| p.contains(words)).count();
    assert_eq!((count("Green button"), count("Blue button")), (1, 0));
    s.service.shutdown();
}

/// Nothing changed in between: the agent that comes back finds its message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_that_comes_back_reads_the_point_that_waited() {
    let env = Env::no_repo();
    let (mut s, _, first, _) = queued(&env).await;
    send(&s, &[first]).await;
    s.service.crash();
    s.service = again(&env, &s.puppets);
    assert_eq!(point(&s, first).await["state"], "sent");
    let path = format!("/executions/{}/resume", s.run);
    s.service.post(&path, json!({})).await;
    let lead = s.puppets.wait("lead", 1).await;
    lead.end_turn();
    wait_state(&s, first, "doing").await;
    let all = s.puppets.all_prompts();
    let count = all.iter().filter(|p| p.contains("Blue button")).count();
    assert_eq!(count, 1, "{all:?}");
    s.service.shutdown();
}

/// The service dies between its intention and the message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_before_the_message_gives_the_point_back() {
    let env = Env::no_repo();
    let (mut s, _, first, _) = queued(&env).await;
    send(&s, &[first]).await;
    s.service.crash();
    cut(&env.task_folder(&s.task).events(), is_sent);
    let run = s.run.as_str().into();
    cut(&env.folder_of(&s.run).run_events(&run), |event| {
        event["type"] == "human_message"
    });

    s.service = again(&env, &s.puppets);
    let back = point(&s, first).await;
    assert_eq!(back["state"], "available", "{back}");
    assert_eq!(back["rounds"], Value::Null, "{back}");
    let path = format!("/executions/{}/resume", s.run);
    s.service.post(&path, json!({})).await;
    let lead = s.puppets.wait("lead", 1).await;
    assert_eq!(send(&s, &[first]).await.0, StatusCode::OK);
    lead.end_turn();
    wait_state(&s, first, "doing").await;
    assert_eq!(heard(&lead, "Blue button"), 1);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_promised_point_leaves_with_the_next_message() {
    let env = Env::no_repo();
    let (s, lead, first, second) = queued(&env).await;
    let promise = |ids: Vec<u64>, to: Value| json!({ "ids": ids, "to": to });
    let body = promise(vec![first, second], json!("next_batch"));
    let (status, error) = at(&s, Method::PUT, "/promise", Some(body)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    let body = promise(vec![second], Value::Null);
    at(&s, Method::PUT, "/promise", Some(body)).await;
    let now = point(&s, first).await;
    assert_eq!(
        (&now["state"], &now["promised"]),
        (&json!("available"), &json!("next_batch"))
    );
    assert_eq!(point(&s, second).await["promised"], Value::Null);

    // Nothing leaves by itself.
    lead.ok("read_document", json!({})).await;
    assert_eq!(heard(&lead, "Blue button"), 0);
    let path = format!("/tasks/{}/messages", s.task);
    let message = json!({ "text": "How is it going?" });
    s.service.post(&path, message).await;
    lead.end_turn();
    wait_for("the message", || async {
        (heard(&lead, "How is it going?") == 1).then_some(())
    })
    .await;
    wait_for("the point on its way", || async {
        (point(&s, first).await["state"] != "available").then_some(())
    })
    .await;
    lead.end_turn();
    let now = wait_state(&s, first, "doing").await;
    assert_eq!(now["promised"], Value::Null, "{now}");
    assert_eq!(heard(&lead, "Blue button"), 1);
    assert_eq!(point(&s, second).await["state"], "available");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_can_take_an_unsent_point_at_the_users_request() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let path = format!("/tasks/{}/points", s.task);
    let added = s
        .service
        .post(
            &path,
            json!({ "text": "Speed up the menu\n\nOn the first click." }),
        )
        .await;
    let id = added["id"].as_u64().unwrap();
    let key = format!("task-points#{id}");
    let doc = json!({ "name": "task-points" });
    let read = lead.ok("read_document", doc.clone()).await;
    let text = read["text"].as_str().unwrap();
    assert!(text.contains("1 point(s) have not been sent"));
    assert!(text.contains(&format!("`{key}` (point 1, not sent)")));
    assert!(!text.contains("On the first click."));
    lead.refused("update_item", json!({ "item": key, "status": "doing" }))
        .await;
    lead.refused(
        "update_item",
        crate::documents::update(&key, "done", "Fixed."),
    )
    .await;
    assert_eq!(point(&s, id).await["state"], "available");

    let path = format!("/tasks/{}/messages", s.task);
    s.service
        .post(&path, json!({ "text": "Take the point I just added." }))
        .await;
    lead.ok(
        "update_items",
        json!({ "items": [
        { "id": key, "status": "doing", "note": "User said: Take the point I just added." }
    ] }),
    )
    .await;
    let taken = wait_state(&s, id, "doing").await;
    assert_eq!(taken["item"]["agent"]["execution"], s.run.as_str());
    let read = lead.ok("read_document", doc).await;
    let text = read["text"].as_str().unwrap();
    assert!(text.contains("On the first click.") && !text.contains("Points not sent"));
    lead.ok(
        "update_item",
        crate::documents::update(&key, "done", "Verified first click."),
    )
    .await;
    wait_state(&s, id, "to_check").await;
}
