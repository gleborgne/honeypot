//! Points that become a task of their own.

use crate::common::*;
use crate::document_answers::again;
use crate::documents::{start, update};
use crate::points::{add, cut, id, points};
use crate::points_sending::{at, point, send, wait_state};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn points_leave_for_a_new_task_that_says_where_they_come_from() {
    let env = Env::no_repo();
    let mut s = start(&env).await;
    s.puppets.queue_messages();
    let lead = s.puppets.wait("lead", 0).await;
    for text in ["Blue button", "Bigger logo", "Stays here"] {
        add(&s.service, &s.task, text, None).await;
    }
    let ids: Vec<u64> = points(&s.service, &s.task).await.iter().map(id).collect();
    // The first one is on its way: its agent must not read it any more.
    assert_eq!(send(&s, &ids[..1]).await.0, StatusCode::OK);

    let body = json!({ "ids": [ids[0], ids[1]], "title": "Colours" });
    let (status, made) = at(&s, Method::POST, "/to-task", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let new = made["task"].as_str().unwrap().to_owned();
    lead.end_turn();
    lead.ok("read_document", json!({})).await;
    for id in &ids[..2] {
        let left = point(&s, *id).await;
        assert_eq!(left["state"], "dropped", "{left}");
        assert_eq!(left["moved_to"], new.as_str());
        let path = format!("/{id}/restore");
        let (status, error) = at(&s, Method::POST, &path, Some(json!({}))).await;
        assert_eq!(status, StatusCode::CONFLICT, "{error}");
    }
    assert_eq!(point(&s, ids[2]).await["state"], "available");
    let prompts = lead.prompts().join("\n");
    assert!(!prompts.contains("Blue button"), "{prompts}");

    let task = s.service.get(&format!("/tasks/{new}")).await;
    assert_eq!(task["title"], "Colours", "{task}");
    assert_eq!(task["follows"]["task"], s.task.as_str());
    let texts = |all: &[Value]| -> Vec<Value> { all.iter().map(|p| p["text"].clone()).collect() };
    let there = points(&s.service, &new).await;
    assert_eq!(texts(&there), ["Blue button", "Bigger logo"]);
    assert!(there.iter().all(|p| p["promised"] == "next_batch"));

    // Again: they are gone.
    let body = json!({ "ids": [ids[0]] });
    let (status, error) = at(&s, Method::POST, "/to-task", Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");

    // The service had died after the first one: the next start moves the other one.
    s.service.crash();
    let second = |event: &Value| {
        event["type"] == "point_changed"
            && event["id"] == ids[1]
            && event.to_string().contains(&new)
    };
    cut(&env.task_folder(&s.task).events(), second);
    cut(&env.task_folder(&new).events(), |event| {
        event["type"] == "point_added" && event["text"] == "Bigger logo"
    });
    s.service = again(&env, &s.puppets);
    let there = points(&s.service, &new).await;
    assert_eq!(texts(&there), ["Blue button", "Bigger logo"]);
    assert_eq!(point(&s, ids[1]).await["moved_to"], new.as_str());

    // Its first launch takes them without being asked.
    let path = format!("/projects/{PROJECT}/tasks/{new}/executions");
    s.service
        .post(&path, json!({ "orchestration": "team" }))
        .await;
    let next = s.puppets.wait("lead", 1).await;
    let first = next.prompts().remove(0);
    assert!(
        first.contains("Blue button") && first.contains("Bigger logo"),
        "{first}"
    );
    s.service.shutdown();
}

/// A stop in the middle of the move, then a point somebody added to the new task: the count of its
/// points says nothing of those that arrived.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_cut_by_a_stop_loses_no_point() {
    for promised in [false, true] {
        let env = Env::no_repo();
        let mut s = start(&env).await;
        s.puppets.wait("lead", 0).await;
        for text in ["Blue button", "Bigger logo"] {
            add(&s.service, &s.task, text, None).await;
        }
        let ids: Vec<u64> = points(&s.service, &s.task).await.iter().map(id).collect();
        let body = json!({ "ids": ids });
        let (status, made) = at(&s, Method::POST, "/to-task", Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{made}");
        let new = made["task"].as_str().unwrap().to_owned();
        s.service.crash();
        cut(&env.task_folder(&s.task).events(), |event| {
            event["type"] == "point_changed" && event["id"] == ids[1]
        });
        let there = env.task_folder(&new).events();
        if promised {
            // The second one was not written, and somebody added another one since.
            cut(&there, |event| {
                event["type"] == "point_added" && event["text"] == "Bigger logo"
            });
            let journal = std::fs::read_to_string(&there).unwrap();
            let last: Value = serde_json::from_str(journal.lines().last().unwrap()).unwrap();
            let mut other = last.clone();
            other["seq"] = json!(last["seq"].as_u64().unwrap() + 1);
            other["event"] = json!({
                "type": "point_added", "text": "Not from there", "review": false, "replaces": null,
            });
            std::fs::write(&there, format!("{journal}{other}\n")).unwrap();
        } else {
            // It was written, without its promise.
            let mut added = false;
            cut(&there, |event| {
                let promise = added && event["type"] == "points_promised";
                added |= event["text"] == "Bigger logo";
                promise
            });
        }
        s.service = again(&env, &s.puppets);
        assert_eq!(point(&s, ids[1]).await["moved_to"], new.as_str());
        let there = points(&s.service, &new).await;
        let arrived = there.iter().filter(|p| p["text"] == "Bigger logo");
        let arrived: Vec<&Value> = arrived.collect();
        assert_eq!(arrived.len(), 1, "{promised}: {there:?}");
        assert_eq!(arrived[0]["promised"], "next_batch", "{promised}");
        s.service.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answered_point_ends_its_move_after_a_stop() {
    let env = Env::no_repo();
    let mut s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    add(&s.service, &s.task, "Blue button", None).await;
    let one = id(&points(&s.service, &s.task).await[0]);
    send(&s, &[one]).await;
    wait_state(&s, one, "doing").await;
    let done = update(&format!("task-points#{one}"), "done", "Done.");
    lead.ok("update_item", done).await;
    wait_state(&s, one, "to_check").await;
    let body = json!({ "ids": [one] });
    let (status, made) = at(&s, Method::POST, "/to-task", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let new = made["task"].as_str().unwrap().to_owned();
    s.service.crash();
    cut(&env.task_folder(&s.task).events(), |event| {
        event["type"] == "point_changed" && event.to_string().contains("moved_to")
    });
    // Written there, without its promise.
    cut(&env.task_folder(&new).events(), |event| {
        event["type"] == "points_promised"
    });
    s.service = again(&env, &s.puppets);
    assert_eq!(point(&s, one).await["moved_to"], new.as_str());
    let there = points(&s.service, &new).await;
    assert_eq!(there.len(), 1, "{there:?}");
    assert_eq!(there[0]["promised"], "next_batch", "{there:?}");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pictures_of_a_note_go_with_its_point() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    add(&s.service, &s.task, "Blue button", None).await;
    let one = id(&points(&s.service, &s.task).await[0]);
    send(&s, &[one]).await;
    wait_state(&s, one, "doing").await;
    let done = update(&format!("task-points#{one}"), "done", "Done.");
    lead.ok("update_item", done).await;
    let files = env.task_folder(&s.task).files();
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("photo.png"), "png").unwrap();
    let body = json!({ "good": false, "note": "Like ![this](attachments/photo.png)" });
    let (status, error) = at(&s, Method::POST, &format!("/{one}/judge"), Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{error}");
    // The note of the human shows it too.
    let file = format!("/tasks/{}/attachments/photo.png", s.task);
    let (status, error) = s.service.call(Method::DELETE, &file, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    let body = json!({ "ids": [one] });
    let (status, made) = at(&s, Method::POST, "/to-task", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let new = made["task"].as_str().unwrap();
    let text = points(&s.service, new).await[0]["text"].clone();
    assert!(text.as_str().unwrap().contains("photo.png"), "{text}");
    assert!(env.task_folder(new).files().join("photo.png").exists());
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_point_at_work_leaves_its_agent() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    add(
        &s.service,
        &s.task,
        "Blue button\nas on the home page",
        None,
    )
    .await;
    let first = id(&points(&s.service, &s.task).await[0]);
    send(&s, &[first]).await;
    wait_state(&s, first, "doing").await;
    let body = json!({ "ids": [first] });
    let (status, made) = at(&s, Method::POST, "/to-task", Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let path = format!("/tasks/{}", made["task"].as_str().unwrap());
    assert_eq!(s.service.get(&path).await["title"], "Blue button");
    wait_for("the agent to know", || async {
        let last = lead.prompts().pop()?;
        last.contains("do not work on it any more").then_some(())
    })
    .await;
    s.service.shutdown();
}
