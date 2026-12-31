//! A start for later, and the tasks to wait for.

use super::*;
use honeypot_client::board::BoardTask;

/// A task that never started, in a project.
fn draft(phone: &Phone) -> BoardTask {
    let board = phone.pc.board().expect("board");
    let mut drafts = board.into_iter().filter(|task| {
        task.status.is_none() && task.project().is_some() && task.scheduled.is_none()
    });
    drafts.next().expect("a draft")
}

async fn body(phone: &Phone, task: &BoardTask, at: &str) -> Value {
    let runners = phone.read(&format!("/api/tasks/{}/runners", task.id)).await;
    let mut runners = runners.as_array().expect("runners").iter();
    let safe = runners.find(|r| r["confirm"].is_null()).expect("a runner");
    json!({
        "at": at,
        "runner": safe["id"],
        "revision": safe["revision"],
        "project": task.project().expect("project").as_str(),
        "confirmed": false,
    })
}

#[tokio::test]
async fn a_start_is_planned_changed_and_cancelled() {
    let phone = Phone::on(MockClient::new()).await;
    let task = draft(&phone);
    let path = format!("/api/tasks/{}", task.id);
    assert_eq!(phone.read(&path).await["can_plan"], true);
    for at in ["2099-12-02T08:00:00Z", "2099-12-03T09:30:00Z"] {
        phone
            .write(&format!("{path}/plan"), body(&phone, &task, at).await)
            .await;
        let view = phone.read(&format!("{path}/plan")).await;
        assert_eq!(view["planned_at"], at);
        assert_eq!(view["planned"], phone.read(&path).await["planned"]);
    }
    phone.write(&format!("{path}/unplan"), json!({})).await;
    let view = phone.read(&format!("{path}/plan")).await;
    assert_eq!(view["planned"], Value::Null);
}

#[tokio::test]
async fn a_start_is_not_planned_in_the_past_nor_from_an_old_screen() {
    let phone = Phone::on(MockClient::new()).await;
    let task = draft(&phone);
    let path = format!("/api/tasks/{}/plan", task.id);
    let past = body(&phone, &task, "2020-01-01T08:00:00Z").await;
    assert_eq!(phone.refused(&path, past).await, (400, "past_date".into()));
    let mut old = body(&phone, &task, "2099-12-02T08:00:00Z").await;
    old["revision"] = json!("old");
    assert_eq!(phone.refused(&path, old).await, conflict("recipe_changed"));
    let mut pushing = body(&phone, &task, "2099-12-02T08:00:00Z").await;
    let runners = phone.read(&format!("/api/tasks/{}/runners", task.id)).await;
    let asks = (runners.as_array().expect("runners").iter()).find(|r| !r["confirm"].is_null());
    let asks = asks.expect("one that asks first");
    pushing["runner"] = asks["id"].clone();
    pushing["revision"] = asks["revision"].clone();
    assert_eq!(
        phone.refused(&path, pushing).await,
        conflict("confirmation_required")
    );
}

#[tokio::test]
async fn a_task_waits_for_another_one_until_told_not_to() {
    let phone = Phone::on(MockClient::new()).await;
    let task = draft(&phone);
    let path = format!("/api/tasks/{}", task.id);
    let before = phone.read(&format!("{path}/plan")).await;
    let on = before["others"][0]["id"].clone();
    assert_ne!(on, json!(task.id.as_str()));
    let waits = format!("{path}/waits");
    phone.write(&waits, json!({ "on": on, "wait": true })).await;
    let view = phone.read(&format!("{path}/plan")).await;
    let listed = |view: &Value, list: &str| {
        let lines = view[list].as_array().expect("tasks").clone();
        lines.iter().any(|line| line["id"] == on)
    };
    assert!(listed(&view, "waits_for") && !listed(&view, "others"));
    // It cannot start now, but may be planned for later.
    let shown = phone.read(&path).await;
    assert_eq!(
        (&shown["can_start"], &shown["can_plan"]),
        (&json!(false), &json!(true))
    );
    phone
        .write(&waits, json!({ "on": on, "wait": false }))
        .await;
    let view = phone.read(&format!("{path}/plan")).await;
    assert!(!listed(&view, "waits_for"));
}
