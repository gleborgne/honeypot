//! The routes of the points: what they show, what they change, and what they refuse.

use super::*;

/// The id of the point `number` of the list, wherever it is.
fn id_of(list: &Value, number: u64) -> u64 {
    let groups = list["groups"].as_array().expect("groups").iter();
    let rows = groups.map(|group| &group["rows"]);
    let mut rows = rows.chain([&list["closed"]["rows"]]);
    rows.find_map(|rows| {
        let mut rows = rows.as_array()?.iter();
        let row = rows.find(|row| row["number"] == number)?;
        row["key"]["id"].as_u64()
    })
    .expect("a point")
}

fn marks(list: &Value) -> Vec<&str> {
    let groups = list["groups"].as_array().expect("groups").iter();
    groups.filter_map(|group| group["mark"].as_str()).collect()
}

#[tokio::test]
async fn the_list_and_a_point_say_what_the_pc_says() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let list = site.read("/api/tasks/t-mails/points", &pass).await.json();
    let states = ["to_check", "to_resume", "sent", "doing", "available"];
    assert_eq!(marks(&list), states, "{list}");
    let dropped = id_of(&list, 7);
    let page = format!("/api/tasks/t-mails/points/{dropped}");
    let page = site.read(&page, &pass).await.json();
    assert_eq!(page["mark"], "dropped", "{page}");
    assert_eq!(page["main"][0]["kind"], "restore");

    let across = site.read("/api/points", &pass).await.json();
    assert!(across["count"].as_u64().expect("a count") > 0, "{across}");

    // For me: on their task only, and no agent is told.
    let list = site.read("/api/tasks/t-vague/points", &pass).await.json();
    assert_eq!(marks(&list).last(), Some(&"private"), "{list}");
    let kept = "/api/tasks/t-vague/private-points/private-1";
    let page = site.read(kept, &pass).await.json();
    assert_eq!(page["mark"], "private", "{page}");
    assert!(page["delete_held"]["undo"].is_string());
}

#[tokio::test]
async fn a_point_is_judged_once_and_the_opinion_can_be_taken_back() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let path = "/api/tasks/t-mails/points";
    let list = site.read(path, &pass).await.json();
    let english = id_of(&list, 9);
    let judge = format!("{path}/{english}/judge");
    let good = json!({ "key": "a", "good": true });
    let done = site.write(&judge, &pass, good.clone()).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.json());
    // The same tap twice is one opinion.
    let again = site.write(&judge, &pass, good).await;
    assert_eq!(again.json(), done.json());
    let call = done.json()["undo"]["call"].clone();
    let undo = site.write(&format!("{path}/undo"), &pass, call).await;
    assert_eq!(undo.status, StatusCode::NO_CONTENT, "{}", undo.json());
    let list = site.read(path, &pass).await.json();
    assert_eq!(list["groups"][0]["rows"][0]["number"], 9, "{list}");

    // Not offered now: nothing is done.
    let act = format!("{path}/{english}/act");
    let restore = json!({ "key": "b", "gesture": "restore" });
    let refusal = site.write(&act, &pass, restore).await.refusal();
    assert_eq!(refusal, refused(409, "state_changed"));
}

#[tokio::test]
async fn a_new_point_is_shared_or_kept_and_the_band_sends_it() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let path = "/api/tasks/t-mails/points";
    let empty = json!({ "key": "e", "text": "  " });
    let refusal = site.write(path, &pass, empty).await.refusal();
    assert_eq!(refusal, refused(400, "empty_point"));

    let kept = json!({ "key": "k", "text": "For me", "private": true });
    let kept = site.write(path, &pass, kept).await.json();
    assert_eq!(kept["undo"]["call"]["kind"], "delete_private", "{kept}");

    let new = json!({ "key": "n", "text": "A new one" });
    let noted = site.write(path, &pass, new).await.json();
    let id = noted["undo"]["call"]["id"].as_u64().expect("an id");
    // As many as the list has: an address could not hold them.
    let many: Vec<u64> = (1_000_000..1_000_200).chain([id]).collect();
    let body = json!({ "ids": many });
    let band = site.write(&format!("{path}/band"), &pass, body).await;
    let band = band.json();
    let way = band["band"]["way"].clone();
    assert_eq!(way["kind"], "agent", "{band}");
    let send = json!({ "key": "s", "ids": [id], "way": way });
    let sent = site.write(&format!("{path}/send"), &pass, send).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.json());

    let task = json!({ "key": "t", "ids": [id_of(&sent_list(&site, &pass).await, 2)] });
    let moved = site.write(&format!("{path}/task"), &pass, task).await;
    assert_eq!(moved.status, StatusCode::OK, "{}", moved.json());
}

async fn sent_list(site: &Site, pass: &str) -> Value {
    site.read("/api/tasks/t-mails/points", pass).await.json()
}

#[tokio::test]
async fn an_unknown_task_a_point_or_a_private_one_of_another_task_is_not_found() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let not_found = refused(404, "not_found");
    for path in [
        "/api/tasks/nowhere/points",
        "/api/tasks/nowhere/points/1",
        "/api/tasks/t-mails/points/999999",
        "/api/tasks/t-mails/points/x",
        "/api/tasks/t-mails/private-points/private-1",
    ] {
        let refusal = site.read(path, &pass).await.refusal();
        assert_eq!(refusal, not_found, "{path}");
    }
    for (what, body) in [
        ("edit", json!({ "text": "mine now" })),
        ("delete", json!({})),
        ("share", json!({ "key": "k" })),
    ] {
        let path = format!("/api/tasks/t-mails/private-points/private-1/{what}");
        let refusal = site.write(&path, &pass, body).await.refusal();
        assert_eq!(refusal, not_found, "{what}");
    }
    let call = json!({ "kind": "delete_private", "id": "private-1" });
    let undo = site
        .write("/api/tasks/t-mails/points/undo", &pass, call)
        .await;
    assert_eq!(undo.refusal(), not_found);
    // Still there.
    let kept = "/api/tasks/t-vague/private-points/private-1";
    assert_eq!(site.read(kept, &pass).await.status, StatusCode::OK);
}

/// Every write goes through the same door as the others: from another page, nothing is done.
#[tokio::test]
async fn a_write_from_another_origin_changes_no_point() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let new = json!({ "key": "k", "text": "A new one" });
    let path = "/api/tasks/t-mails/points";
    let request = without(post(LAN, path, &pass, &new), header::ORIGIN);
    let refusal = send(&site.lan, request).await.refusal();
    assert_eq!(refusal, refused(403, "bad_origin"));
}
