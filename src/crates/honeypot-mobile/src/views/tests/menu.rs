//! The menu of a card opens from what the Board says: it must offer what the task itself offers.

use super::*;

#[tokio::test]
async fn the_board_offers_what_the_task_offers() {
    let phone = Phone::on(MockClient::new()).await;
    let board = phone.read("/api/board").await;
    let rows = (board["groups"].as_array().expect("groups").iter()).flat_map(|group| {
        let kind = group["kind"].as_str().expect("kind");
        let rows = group["rows"].as_array().expect("rows").iter();
        rows.map(move |row| (kind, row))
    });
    let (mut seen, mut ran, mut credit) = (0, 0, 0);
    for (kind, row) in rows {
        let id = row["id"].as_str().expect("id");
        let task = phone.read(&format!("/api/tasks/{id}")).await;
        for (key, offered) in row["menu"].as_object().expect("menu") {
            assert_eq!(offered, &task[key], "{id}: {key}");
        }
        // The colour of the header, too. "To watch" and "Pinned" gather tasks of any group.
        match kind {
            "your_turn" => assert_eq!(task["tone"], "yours", "{id}"),
            "moving" => assert_eq!(task["tone"], "going", "{id}"),
            "watch" | "pinned" => {}
            _ => assert_eq!(task["tone"], "quiet", "{id}: {kind}"),
        }
        seen += 1;
        ran += usize::from(!row["menu"]["execution"].is_null());
        credit += usize::from(!row["menu"]["credit"].is_null());
    }
    assert!(seen > ran && ran > 0 && credit > 0, "{seen} {ran} {credit}");
}
