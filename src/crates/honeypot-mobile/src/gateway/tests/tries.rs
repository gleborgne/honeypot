//! What only the human can try: the list of the phone, its answers, and the way back.

use honeypot_client::board::BoardClient;
use honeypot_client::tries::TriesClient;

use super::*;

const FIRST: &str = "/api/tasks/t-csv/documents/resume/tries/t3/answer";

fn texts(view: &Value) -> Vec<String> {
    let groups = view["groups"].as_array().expect("groups");
    let rows = groups
        .iter()
        .flat_map(|g| g["rows"].as_array().expect("rows"));
    rows.map(|row| row["text"].as_str().expect("text").to_owned())
        .collect()
}

fn text_of(site: &Site, id: &str) -> String {
    let all = site.client.tries().expect("tries");
    let found = all.into_iter().find(|one| one.id == id);
    found.expect("the try").text
}

#[tokio::test]
async fn a_try_that_works_leaves_the_list_and_comes_back_when_undone() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let before = site.read("/api/tries", &pass).await.json();
    assert_eq!(before["groups"][0]["title"], "On your phone", "{before}");
    let text = text_of(&site, "t3");
    assert!(texts(&before).contains(&text));
    let board = site.read("/api/board", &pass).await.json();
    assert_eq!(board["to_try"], "5 to try");

    let ok = json!({ "verdict": "ok", "text": text });
    let reply = site.write(FIRST, &pass, ok).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    let after = site.read("/api/tries", &pass).await.json();
    assert!(!texts(&after).contains(&text));
    let board = site.read("/api/board", &pass).await.json();
    assert_eq!(board["to_try"], "4 to try");

    let undo = json!({ "verdict": null, "text": text });
    assert_eq!(site.write(FIRST, &pass, undo).await.status, StatusCode::OK);
    assert_eq!(site.read("/api/tries", &pass).await.json(), before);
}

#[tokio::test]
async fn what_is_wrong_becomes_a_point_of_the_task() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let points = |site: &Site| {
        let task = site.client.board_task(&"t-csv".into()).expect("the task");
        task.points.len()
    };
    let before = points(&site);
    let text = text_of(&site, "t3");
    let ko = json!({ "verdict": "ko", "note": "The accents are wrong", "text": text });
    let reply = site.write(FIRST, &pass, ko).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    assert_eq!(points(&site), before + 1);
}

#[tokio::test]
async fn an_answer_says_what_it_is_about() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    for body in [
        json!({ "verdict": "ok" }),
        json!({ "verdict": "always", "text": "x" }),
    ] {
        let reply = site.write(FIRST, &pass, body).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    }
    let unknown = FIRST.replace("t3", "gone");
    let reply = site
        .write(&unknown, &pass, json!({ "verdict": "ok", "text": "x" }))
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(site.client.tries().expect("tries").len(), 5);
}
