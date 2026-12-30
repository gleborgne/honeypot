//! What the answer to a review does of the points: choices for those still open, the ones
//! nobody looked at accepted by an approval, and corrections that leave together or not at all.

use crate::document_answers::heard;
use crate::points::{add, cut, id, points};
use crate::points_sending::{at, point, send, wait_state};
use crate::review_guide::{Reviewed, of, reviewed};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// Two points done, the second one refused by the human.
async fn one_refused() -> Reviewed {
    let r = reviewed(&["Menu", "Escape"]).await;
    r.does(r.ids[0], "menu.ts", "open\n").await;
    r.does(r.ids[1], "keys.ts", "escape\n").await;
    r.completes().await;
    r.judge(r.ids[1], false, Some("not on the phone")).await;
    r
}

async fn approve(r: &Reviewed, open: Option<&str>) -> (StatusCode, Value) {
    let guide = r.guide().await;
    let request = guide["request"].as_str().unwrap();
    let mut body = json!({ "kind": "approve", "message": "Nice." });
    if let Some(open) = open {
        body["open"] = json!(open);
    }
    let path = format!("/executions/{}/requests/{request}/answer", r.s.run);
    r.s.service.call(Method::POST, &path, Some(body)).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_points_need_a_choice_and_the_work_can_be_approved_without_them() {
    let r = one_refused().await;
    let (menu, escape) = (r.ids[0], r.ids[1]);
    assert_eq!(r.guide().await["open_points"], json!([escape]));
    let (status, error) = approve(&r, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "open_points");
    // The same for the call that also closes the task, and nothing was done.
    let close = format!("/tasks/{}/approve-and-close", r.s.task);
    let body = json!({ "request": r.guide().await["request"] });
    let (status, error) = r.s.service.call(Method::POST, &close, Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "open_points");
    assert_eq!(point(&r.s, menu).await["state"], "to_check");

    let (status, decided) = approve(&r, Some("accept")).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided, json!({ "accepted": 1, "open": "accept" }));
    assert_eq!(point(&r.s, menu).await["state"], "good");
    let left = point(&r.s, escape).await;
    assert_eq!(left["state"], "dropped", "{left}");
    // In the language of the machine.
    let why = |lang: &String| honeypot_i18n::translate_in(lang, "review.point_left_out", &[]);
    let mut languages = honeypot_i18n::supported_locales().into_iter();
    assert!(
        languages.any(|lang| left.to_string().contains(&why(&lang))),
        "{left}"
    );
    r.s.service.wait_for_status(&r.s.run, "succeeded").await;
    // What was before their eyes is in the journal.
    let path = format!("/executions/{}/events", r.s.run);
    let events = r.s.service.get(&path).await;
    let mut all = events
        .as_array()
        .or(events["events"].as_array())
        .unwrap()
        .iter();
    let answered = all.find(|e| e["event"]["type"] == "gate_answered").unwrap();
    let saw = &answered["event"]["saw"];
    assert!(saw["code"].is_string(), "{answered}");
    assert_eq!(saw["points"], json!([escape]));
    assert_eq!(
        saw["open"],
        json!({ "choice": "accept", "points": [escape] })
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn approval_can_mark_open_points_good_including_an_unsent_point() {
    let r = one_refused().await;
    add(&r.s.service, &r.s.task, "Try it on the phone", None).await;
    let unsent = id(points(&r.s.service, &r.s.task).await.last().unwrap());
    let guide = r.guide().await;
    let open = guide["open_points"].as_array().unwrap();
    assert_eq!(open.len(), 2);
    assert!(open.contains(&json!(r.ids[1])) && open.contains(&json!(unsent)));

    let (status, decided) = approve(&r, Some("mark_done")).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided, json!({ "accepted": 1, "open": "mark_done" }));
    for id in [r.ids[0], r.ids[1], unsent] {
        let accepted = point(&r.s, id).await;
        assert_eq!(accepted["state"], "good", "{accepted}");
        assert_eq!(accepted["item"]["status"], "verified", "{accepted}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_points_become_a_task_that_follows() {
    let r = one_refused().await;
    let close = format!("/tasks/{}/approve-and-close", r.s.task);
    let body = json!({ "request": r.guide().await["request"], "open": "new_task" });
    let (status, report) = r.s.service.call(Method::POST, &close, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["open"], "new_task", "{report}");
    let new = report["follow_up"].as_str().unwrap();
    let there = points(&r.s.service, new).await;
    assert_eq!(there.len(), 1, "{there:?}");
    assert_eq!(there[0]["item"]["title"], "Escape", "{there:?}");
    assert_eq!(point(&r.s, r.ids[1]).await["state"], "dropped");
    assert!(report["task"]["closed_at"].is_string(), "{report}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_points_sent_back_keep_the_task_open() {
    let r = one_refused().await;
    let close = format!("/tasks/{}/approve-and-close", r.s.task);
    let body = json!({ "request": r.guide().await["request"], "open": "send_back" });
    let (status, report) = r.s.service.call(Method::POST, &close, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["open"], "send_back", "{report}");
    assert_eq!(report["task"]["closed_at"], Value::Null, "{report}");
    let lead = r.s.puppets.wait("lead", 1).await;
    let words = lead.prompts()[0].clone();
    assert!(words.contains("not on the phone"), "{words}");
    // The one they did not look at is not accepted.
    assert_eq!(point(&r.s, r.ids[0]).await["state"], "to_check");
    assert_eq!(point(&r.s, r.ids[1]).await["state"], "doing");
}

/// The last open point was found good on another screen just before: the choice means nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_choice_for_open_points_never_approves_when_none_is_open() {
    let r = one_refused().await;
    r.judge(r.ids[1], true, None).await;
    let close = format!("/tasks/{}/approve-and-close", r.s.task);
    for choice in ["send_back", "new_task"] {
        let (status, error) = approve(&r, Some(choice)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{error}");
        assert_eq!(error["error"]["code"], "nothing_open", "{error}");
        let body = json!({ "request": r.guide().await["request"], "open": choice });
        let (status, error) = r.s.service.call(Method::POST, &close, Some(body)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{error}");
        assert_eq!(error["error"]["code"], "nothing_open", "{error}");
    }
    assert_eq!(point(&r.s, r.ids[0]).await["state"], "to_check");
    // To approve without them says the same as a plain approval.
    let (status, decided) = approve(&r, Some("accept")).await;
    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided, json!({ "accepted": 1 }));
}

/// The service stops between the approval and what it does of the points.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_after_the_approval_does_the_rest_once() {
    for choice in ["accept", "new_task"] {
        let r = one_refused().await;
        let (status, decided) = approve(&r, Some(choice)).await;
        assert_eq!(status, StatusCode::OK, "{decided}");
        r.s.service.wait_for_status(&r.s.run, "succeeded").await;
        let (menu, escape) = (r.ids[0], r.ids[1]);
        let Reviewed { env, s, .. } = r;
        s.service.crash();
        let good = |event: &Value| {
            event["type"] == "point_changed"
                && event["id"] == menu
                && event["change"].to_string().contains("judged")
        };
        cut(&env.task_folder(&s.task).events(), good);

        let service = env.start();
        let now = points(&service, &s.task).await;
        let state = |id: u64| now.iter().find(|p| p["id"] == id).unwrap()["state"].clone();
        assert_eq!(state(menu), "good", "{now:?}");
        assert_eq!(state(escape), "dropped", "{now:?}");
        let tasks = service.get("/tasks").await;
        let there = "Escape\\n\\nnot on the phone";
        let followers = tasks.to_string().matches(there).count();
        assert_eq!(followers, usize::from(choice == "new_task"), "{tasks}");
        service.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn corrections_leave_together_or_not_at_all() {
    let mut r = one_refused().await;
    add(&r.s.service, &r.s.task, "Bigger logo", None).await;
    let promised = id(points(&r.s.service, &r.s.task).await.last().unwrap());
    let body = json!({ "ids": [promised], "to": "review" });
    let (status, error) = at(&r.s, Method::PUT, "/promise", Some(body)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    add(&r.s.service, &r.s.task, "Later", None).await;
    let later = id(points(&r.s.service, &r.s.task).await.last().unwrap());
    let request = r.guide().await["request"].clone();

    // The code changed under their eyes: nothing leaves.
    let body = json!({ "request": request, "seen": "old", "message": "Go on." });
    let (status, error) = at(&r.s, Method::POST, "/review", Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "code_changed", "{error}");
    assert_eq!(point(&r.s, r.ids[1]).await["state"], "to_resume");
    assert_eq!(point(&r.s, promised).await["state"], "available");
    // A draft written on another device since: nothing leaves either.
    let body = json!({ "request": request, "draft": 7, "message": "Go on." });
    let (status, error) = at(&r.s, Method::POST, "/review", Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "draft_changed", "{error}");
    assert_eq!(r.s.puppets.count("lead"), 1);

    let comment = json!({
        "path": "menu.ts",
        "lines": { "side": "new", "start": 1, "end": 1 },
        "code": "open",
        "text": "Why?",
    });
    r.sends_back(json!({ "message": "Keep the shortcut.", "comments": [comment] }))
        .await;
    let words = r.lead.prompts().last().unwrap().clone();
    let expected = [
        "Keep the shortcut.",
        "menu.ts:1",
        "Why?",
        "not on the phone",
        "Bigger logo",
    ];
    for expected in expected {
        assert!(words.contains(expected), "{expected}: {words}");
    }
    assert!(!words.contains("Later"), "{words}");
    assert_eq!(point(&r.s, r.ids[1]).await["state"], "doing");
    assert_eq!(point(&r.s, promised).await["state"], "doing");
    assert_eq!(point(&r.s, later).await["state"], "available");
    // Not looked at: still to check, never accepted.
    assert_eq!(point(&r.s, r.ids[0]).await["state"], "to_check");
}

/// A point waits in the messages of the lead, that works again while the review waits.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn corrections_that_are_refused_leave_the_points_with_their_agent() {
    let r = reviewed(&["Menu"]).await;
    r.does(r.ids[0], "menu.ts", "open\n").await;
    r.completes().await;
    let request = r.guide().await["request"].as_str().unwrap().to_owned();
    r.s.puppets.queue_messages();
    let sessions = format!("/executions/{}/sessions", r.s.run);
    let agent = r.s.service.get(&sessions).await[0]["agent"].clone();
    let talk = format!("{sessions}/{}/messages", agent.as_str().unwrap());
    let before = r.s.puppets.count("lead");
    r.s.service
        .post(&talk, json!({ "text": "Tell me more" }))
        .await;
    // It comes back to work while the review waits.
    let lead = r.s.puppets.wait("lead", before).await;
    add(&r.s.service, &r.s.task, "Bigger logo", None).await;
    let waits = id(points(&r.s.service, &r.s.task).await.last().unwrap());
    assert_eq!(send(&r.s, &[waits]).await.0, StatusCode::OK);
    assert_eq!(point(&r.s, waits).await["state"], "sent");
    let path = format!("/executions/{}/requests/{request}/answer", r.s.run);
    let body = json!({ "kind": "approve", "open": "send_back", "message": "Go on.", "draft": 7 });
    let (status, error) = r.s.service.call(Method::POST, &path, Some(body)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "draft_changed", "{error}");
    let now = point(&r.s, waits).await;
    assert_eq!(now["state"], "sent", "{now}");
    lead.end_turn();
    wait_state(&r.s, waits, "doing").await;
    assert_eq!(heard(&lead, "Bigger logo"), 1, "{:?}", lead.prompts());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn corrections_need_something_to_correct() {
    let mut r = reviewed(&["Menu"]).await;
    r.does(r.ids[0], "menu.ts", "open\n").await;
    r.completes().await;
    let request = r.guide().await["request"].clone();
    let empty = json!({ "request": request });
    let (status, error) = at(&r.s, Method::POST, "/review", Some(empty)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
    assert_eq!(error["error"]["code"], "invalid_points");
    // A message is enough.
    r.sends_back(json!({ "message": "Keep the shortcut." }))
        .await;
    r.completes().await;
    let guide = r.guide().await;
    assert_eq!(of(&guide, r.ids[0])["state"], "to_check", "{guide}");
}
