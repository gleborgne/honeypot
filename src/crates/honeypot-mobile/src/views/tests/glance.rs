//! Where every task stands without entering it, and what the human has seen.

use super::*;

fn row<'a>(board: &'a Value, id: &str) -> &'a Value {
    let groups = board["groups"].as_array().expect("groups");
    (groups.iter())
        .flat_map(|group| group["rows"].as_array().expect("rows"))
        .find(|row| row["id"] == id)
        .expect("row")
}

fn line<'a>(board: &'a Value, list: &str, filter: &str) -> &'a Value {
    let lines = board["since"][list].as_array().expect("lines");
    (lines.iter().find(|line| line["filter"] == filter)).expect("line")
}

#[tokio::test]
async fn the_board_says_what_changed_and_how_far_each_task_is() {
    let phone = Phone::on(MockClient::new()).await;
    let board = phone.read("/api/board").await;
    assert!(board["since"]["when"].is_string(), "{}", board["since"]);
    let lines = [
        ("news", "decisions"),
        ("news", "finished"),
        ("standing", "circles"),
    ];
    for (list, filter) in lines {
        let line = line(&board, list, filter);
        let tasks = line["tasks"].as_array().expect("tasks");
        assert!(!tasks.is_empty(), "{line}");
        for task in tasks {
            row(&board, task.as_str().expect("id"));
        }
    }
    let circles = row(&board, "t-azure");
    assert_eq!(circles["circles"], true);
    assert_eq!(circles["mood"], "alert");
    let quota = &row(&board, "t-quota")["measure"];
    assert_eq!(quota["segments"].as_array().expect("segments").len(), 9);
    let words = quota["words"].as_str().expect("words");
    assert!(words.contains('3'), "{words}");
    // No plan: its points are counted.
    assert!(row(&board, "t-mails")["measure"]["words"].is_string());
}

#[tokio::test]
async fn all_seen_is_kept_by_the_service_and_can_be_undone() {
    let phone = Phone::on(MockClient::new()).await;
    let before = phone.read("/api/board").await;
    let (status, seen) = phone.send("POST", "/api/visit/seen", Some(json!({}))).await;
    assert_eq!(status, 200);
    let after = phone.read("/api/board").await;
    assert_eq!(after["since"]["news"], json!([]));
    assert_eq!(after["since"]["standing"], before["since"]["standing"]);
    let undo = json!({ "mark": seen["old_mark"] });
    phone.write("/api/visit/undo", undo).await;
    let back = phone.read("/api/board").await;
    assert_eq!(back["since"], before["since"]);
    let bad = json!({ "mark": "yesterday" });
    assert_eq!(phone.refused("/api/visit/undo", bad).await.0, 400);
}

#[tokio::test]
async fn a_task_is_new_until_it_is_opened() {
    let phone = Phone::on(MockClient::new()).await;
    phone.write("/api/visit/present", json!({})).await;
    let board = phone.read("/api/board").await;
    let groups = board["groups"].as_array().expect("groups");
    let new = (groups.iter())
        .flat_map(|group| group["rows"].as_array().expect("rows"))
        .find(|row| row["is_new"] == true)
        .expect("something new");
    let id = new["id"].as_str().expect("id");
    let opened = format!("/api/tasks/{id}/opened");
    phone.write(&opened, json!({})).await;
    let board = phone.read("/api/board").await;
    assert_eq!(row(&board, id)["is_new"], false);
}

#[tokio::test]
async fn a_task_in_circles_says_why_and_its_alert_can_be_hidden() {
    let phone = Phone::on(MockClient::new()).await;
    let task = phone.read("/api/tasks/t-azure").await;
    let circles = &task["circles"];
    let attempts = circles["attempts"].as_array().expect("attempts");
    assert_eq!(attempts.len(), 4);
    let reason = circles["reason"].as_str().expect("reason");
    assert!(reason.starts_with(char::is_uppercase), "{reason}");
    let alert = circles["alert"].as_str().expect("alert");
    let hide = format!("/api/alerts/{alert}/hide");
    phone.write(&hide, json!({})).await;
    // Hidden from the PC meanwhile: the same.
    phone.write(&hide, json!({})).await;
    // The Board says what else is wrong, and so does the page.
    let mut hidden = vec![alert.to_owned()];
    loop {
        let task = phone.read("/api/tasks/t-azure").await;
        let Some(other) = task["circles"]["alert"].as_str() else {
            assert_eq!(task["circles"], Value::Null);
            break;
        };
        assert!(!hidden.iter().any(|id| id == other), "{other} came back");
        assert_ne!(task["circles"]["title"], circles["title"]);
        phone
            .write(&format!("/api/alerts/{other}/hide"), json!({}))
            .await;
        hidden.push(other.to_owned());
    }
    assert!(hidden.len() > 1, "{hidden:?}");
}

#[tokio::test]
async fn a_request_is_never_hidden_as_an_alert() {
    let phone = Phone::on(MockClient::new()).await;
    let waiting = || phone.pc.inbox().expect("inbox").len();
    let before = waiting();
    let refused = phone.refused("/api/alerts/req-perm/hide", json!({})).await;
    assert_eq!(refused.0, 404);
    assert_eq!(waiting(), before);
}

#[tokio::test]
async fn a_task_says_what_it_asks_where_it_stands_and_who_works() {
    let phone = Phone::on(MockClient::new()).await;
    let task = phone.read("/api/tasks/t-dates").await;
    assert_eq!(task["ask"]["card"]["task"], "t-dates");
    assert_ne!(task["ask"]["sentence"], "");
    assert!(task["stands"]["measure"]["words"].is_string());
    let task = phone.read("/api/tasks/t-azure").await;
    let agents = task["agents"].as_array().expect("agents");
    let working = agents.iter().any(|agent| agent["working"] == true);
    assert!(working, "{agents:?}");
}
