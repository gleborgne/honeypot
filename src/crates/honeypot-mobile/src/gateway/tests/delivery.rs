//! The code of a task and its two ways out, from a phone.

use super::*;

const TASK: &str = "/api/tasks/t-webhook";

async fn lines(site: &Site, pass: &str) -> Vec<Value> {
    let reply = site.read(&format!("{TASK}/branches"), pass).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    reply.json()["lines"].as_array().expect("lines").clone()
}

fn of<'a>(lines: &'a [Value], place: &str) -> &'a Value {
    let found = lines.iter().find(|line| line["place"] == place);
    found.unwrap_or_else(|| panic!("no {place} in {lines:?}"))
}

fn leave(line: &Value, key: &str, way: &str, message: Value) -> Value {
    json!({ "key": key, "place": line["place"], "way": way, "message": message, "seen": line["seen"] })
}

#[tokio::test]
async fn a_phone_merges_once_what_it_looked_at() {
    let site = Site::on(Devices::in_memory(), MockClient::new());
    let pass = site.phone("Phone").await;
    let post = |body: Value| site.write("/api/tasks/t-webhook/leave", &pass, body);

    let before = lines(&site, &pass).await;
    let ready = of(&before, "w-webhook");
    assert_eq!(ready["merge"]["button"], "Merge into main", "{ready}");
    // A file is not committed: the sheet says so, with a message to start from.
    assert!(ready["merge"]["message"].is_string() && ready["propose"].is_object());
    // Without a message, the files of the screen would stay behind.
    let other = post(leave(ready, "a", "merge", Value::Null)).await;
    assert_eq!(other.refusal(), refused(409, "state_changed"));
    for _ in 0..2 {
        let reply = post(leave(ready, "b", "merge", json!("Say hello"))).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
        assert!(reply.json()["solve"].is_null());
    }
    let after = lines(&site, &pass).await;
    assert!(
        !after.iter().any(|line| line["place"] == "w-webhook"),
        "{after:?}"
    );
}

#[tokio::test]
async fn a_pull_request_is_opened_then_shown() {
    let site = Site::on(Devices::in_memory(), MockClient::new());
    let pass = site.phone("Phone").await;
    let before = lines(&site, &pass).await;
    let body = leave(
        of(&before, "w-webhook"),
        "a",
        "pull_request",
        json!("Say hello"),
    );
    let reply = site.write(&format!("{TASK}/leave"), &pass, body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    let after = lines(&site, &pass).await;
    let line = of(&after, "w-webhook");
    assert!(
        line["pull_request"]
            .as_str()
            .expect("address")
            .starts_with("https://")
    );
    // Nothing new to send: it is opened, not made again.
    assert!(line["propose"].is_null() && line["merge"].is_object());
}
