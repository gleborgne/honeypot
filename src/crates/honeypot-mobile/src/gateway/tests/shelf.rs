//! Where a task is put on the Board: aside, pinned, closed, reopened; and the Board of one project.

use super::*;

const BOARD: &str = "/api/board";

impl Site {
    /// The first task of a group of the Board.
    async fn first(&self, pass: &str, kind: &str) -> String {
        let board = self.read(BOARD, pass).await.json();
        let rows = group(&board, kind)["rows"].clone();
        rows[0]["id"].as_str().expect("a task").to_owned()
    }

    async fn holds(&self, pass: &str, kind: &str, task: &str) -> bool {
        let board = self.read(BOARD, pass).await.json();
        let rows = group(&board, kind)["rows"].clone();
        let mut rows = rows.as_array().expect("rows").iter();
        rows.any(|row| row["id"] == task)
    }

    async fn shelf(&self, pass: &str, task: &str) -> Value {
        let view = self.read(&format!("/api/tasks/{task}"), pass).await.json();
        view["shelf"].clone()
    }

    async fn put(&self, pass: &str, task: &str, what: &str, body: Value) -> Reply {
        self.write(&format!("/api/tasks/{task}/{what}"), pass, body)
            .await
    }
}

fn group(board: &Value, kind: &str) -> Value {
    let groups = board["groups"].as_array().expect("groups");
    let found = groups.iter().find(|group| group["kind"] == kind);
    found.expect("the group").clone()
}

#[tokio::test]
async fn a_finished_task_is_put_aside_then_taken_back() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let task = site.first(&pass, "finished").await;
    let shelf = site.shelf(&pass, &task).await;
    let hours: Vec<_> = (shelf["snooze"].as_array().expect("choices").iter())
        .map(|choice| choice["hours"].as_u64().expect("hours"))
        .collect();
    assert_eq!(hours, [4, 8, 24, 48, 72]);
    assert_ne!(shelf["snooze"][0]["back"], "");

    let odd = site.put(&pass, &task, "snooze", json!({ "hours": 5 }));
    assert_eq!(odd.await.status, StatusCode::BAD_REQUEST);
    let done = site.put(&pass, &task, "snooze", json!({ "hours": 4 }));
    assert_eq!(done.await.status, StatusCode::NO_CONTENT);
    assert!(site.holds(&pass, "snoozed", &task).await);
    let shelf = site.shelf(&pass, &task).await;
    assert_eq!(
        (&shelf["can_wake"], &shelf["snooze"]),
        (&json!(true), &json!([]))
    );

    // The second one finds it back already: nothing to refuse.
    for _ in 0..2 {
        let back = site.put(&pass, &task, "snooze", json!({ "hours": null }));
        assert_eq!(back.await.status, StatusCode::NO_CONTENT);
    }
    assert!(site.holds(&pass, "finished", &task).await);
}

#[tokio::test]
async fn a_task_at_work_is_not_put_aside() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let task = site.first(&pass, "moving").await;
    assert_eq!(site.shelf(&pass, &task).await["snooze"], json!([]));
    let refusal = site.put(&pass, &task, "snooze", json!({ "hours": 4 }));
    assert_eq!(refusal.await.refusal(), refused(409, "state_changed"));
}

#[tokio::test]
async fn a_task_is_pinned_then_released() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let task = site.first(&pass, "moving").await;
    assert_eq!(site.shelf(&pass, &task).await["can_pin"], true);
    site.put(&pass, &task, "pin", json!({ "on": true })).await;
    assert!(site.holds(&pass, "pinned", &task).await);
    let board = site.read(BOARD, &pass).await.json();
    assert_eq!(group(&board, "pinned")["rows"][0]["pinned"], true);
    assert_eq!(site.shelf(&pass, &task).await["can_unpin"], true);
    site.put(&pass, &task, "pin", json!({ "on": false })).await;
    assert!(site.holds(&pass, "moving", &task).await);
}

#[tokio::test]
async fn close_all_closes_what_it_names_and_each_one_can_be_reopened() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let board = site.read(BOARD, &pass).await.json();
    let closes = group(&board, "finished")["closes"].clone();
    assert_eq!(group(&board, "moving")["closes"], json!([]));
    let task = closes[0].as_str().expect("one to close").to_owned();
    let early = site.put(&pass, &task, "reopen", json!({})).await;
    assert_eq!(early.refusal(), refused(409, "state_changed"));

    let unasked = site.put(&pass, &task, "close", json!({})).await;
    assert_eq!(unasked.refusal(), refused(409, "confirmation_required"));
    let yes = json!({ "confirmed": true });
    let done = site.put(&pass, &task, "close", yes.clone()).await;
    assert_eq!(done.status, StatusCode::NO_CONTENT);
    assert!(site.holds(&pass, "closed", &task).await);
    let again = site.put(&pass, &task, "close", yes.clone()).await;
    assert_eq!(again.refusal(), refused(409, "state_changed"));

    assert_eq!(site.shelf(&pass, &task).await["can_reopen"], true);
    let back = site.put(&pass, &task, "reopen", json!({})).await;
    assert_eq!(back.status, StatusCode::NO_CONTENT);
    assert!(!site.holds(&pass, "closed", &task).await);

    let working = site.first(&pass, "moving").await;
    let refusal = site.put(&pass, &working, "close", yes).await.refusal();
    assert_eq!(refusal, refused(409, "state_changed"));
}

#[tokio::test]
async fn the_board_is_reduced_to_one_project() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let whole = site.read(BOARD, &pass).await.json();
    assert_eq!(whole["project"], Value::Null);
    let count = |board: &Value| -> usize {
        let groups = board["groups"].as_array().expect("groups").iter();
        groups
            .map(|g| g["rows"].as_array().expect("rows").len())
            .sum()
    };
    let projects = whole["projects"].as_array().expect("projects");
    assert!(projects.len() > 1);
    let mut smaller = 0;
    for project in projects {
        let id = project["id"].as_str().expect("an id");
        let board = site
            .read(&format!("{BOARD}?project={id}"), &pass)
            .await
            .json();
        assert_eq!(&board["project"], project);
        assert_eq!(board["since"], Value::Null);
        assert_eq!(board["projects"], whole["projects"]);
        smaller += usize::from(count(&board) < count(&whole));
    }
    assert!(smaller > 0);
    let gone = site
        .read(&format!("{BOARD}?project=gone"), &pass)
        .await
        .json();
    assert_eq!(gone, whole);
}
