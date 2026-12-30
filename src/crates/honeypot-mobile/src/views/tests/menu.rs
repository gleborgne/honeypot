//! The menu of a card opens from what the Board says: it must offer what the task itself offers.

use super::*;

#[tokio::test]
async fn the_board_offers_what_the_task_offers() {
    let phone = Phone::on(MockClient::new()).await;
    let board = phone.read("/api/board").await;
    let rows = (board["groups"].as_array().expect("groups").iter())
        .flat_map(|group| group["rows"].as_array().expect("rows"));
    let (mut seen, mut ran, mut credit) = (0, 0, 0);
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let task = phone.read(&format!("/api/tasks/{id}")).await;
        for (key, offered) in row["menu"].as_object().expect("menu") {
            assert_eq!(offered, &task[key], "{id}: {key}");
        }
        seen += 1;
        ran += usize::from(!row["menu"]["execution"].is_null());
        credit += usize::from(!row["menu"]["credit"].is_null());
    }
    assert!(seen > ran && ran > 0 && credit > 0, "{seen} {ran} {credit}");
}
