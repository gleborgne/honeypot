//! The projects, and what is read and changed on the sheet of one.

use super::*;

const SHEET: &str = "/api/projects/honeypot";

async fn change(phone: &Phone, key: &str, confirmed: bool, change: Value) -> (u16, Value) {
    let body = json!({ "key": key, "confirmed": confirmed, "change": change });
    phone
        .send("POST", &format!("{SHEET}/change"), Some(body))
        .await
}

fn ids(page: &Value, list: &str) -> Vec<String> {
    let lines = page[list].as_array().expect("lines").iter();
    lines
        .map(|line| line["id"].as_str().expect("id").to_owned())
        .collect()
}

#[tokio::test]
async fn the_list_and_the_page_of_a_project_agree() {
    let phone = Phone::on(MockClient::new()).await;
    let rows = phone.read("/api/projects").await;
    let rows = rows.as_array().expect("rows");
    assert_eq!(rows.len(), phone.pc.projects().expect("projects").len());
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let page = phone.read(&format!("/api/projects/{id}")).await;
        for same in ["name", "place", "chat_waits"] {
            assert_eq!(row[same], page[same], "{id}: {same}");
        }
    }
    let page = phone.read(SHEET).await;
    let memory = phone.read(&format!("{SHEET}/memory")).await;
    assert_eq!(page["facts"], ids(&memory, "proposals").len());
    let waits = page["waits"].as_array().expect("waits");
    assert!(waits.iter().any(|wait| wait["kind"] == "facts"));
    let (status, _) = phone.send("GET", "/api/projects/nowhere", None).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_fact_is_kept_refused_taken_back_and_written_once() {
    let phone = Phone::on(MockClient::new()).await;
    let path = format!("{SHEET}/memory");
    let keep = json!({ "what": "keep_proposal", "id": "p1", "text": null });
    assert_eq!(change(&phone, "k1", false, keep).await.0, 200);
    let refuse = json!({ "what": "refuse_proposal", "id": "p2" });
    assert_eq!(change(&phone, "k2", false, refuse).await.0, 200);
    assert!(ids(&phone.read(&path).await, "proposals").is_empty());
    let back = json!({ "what": "restore_proposal", "id": "p2" });
    assert_eq!(change(&phone, "k3", false, back).await.0, 200);
    assert_eq!(ids(&phone.read(&path).await, "proposals"), ["p2"]);
    let before = ids(&phone.read(&path).await, "facts").len();
    // The same send twice: its first answer was lost.
    for _ in 0..2 {
        let add = json!({ "what": "add_fact", "text": " One idea. " });
        assert_eq!(change(&phone, "k4", false, add).await.0, 200);
    }
    assert_eq!(ids(&phone.read(&path).await, "facts").len(), before + 1);
    let empty = json!({ "what": "add_fact", "text": "  " });
    assert_eq!(change(&phone, "k5", false, empty).await.0, 400);
}

#[tokio::test]
async fn a_repair_that_pushes_is_asked_about_first() {
    let phone = Phone::on(MockClient::new()).await;
    let page = phone.read(&format!("{SHEET}/pulls")).await;
    let pulls = page["pulls"].as_array().expect("pulls");
    let mine = pulls.iter().find(|pull| pull["can_repair"] == true);
    let mine = mine.expect("one to repair");
    let remarks = mine["remarks"].as_array().expect("remarks");
    assert!(
        remarks
            .iter()
            .any(|remark| remark["stranger"] != Value::Null)
    );
    let repair = json!({ "what": "repair", "url": mine["url"] });
    let (status, body) = change(&phone, "k1", false, repair.clone()).await;
    assert_eq!(
        (status, &body["error"]["code"]),
        (409, &json!("confirmation_required"))
    );
    assert_eq!(change(&phone, "k2", true, repair).await.0, 200);
    // To let them do more alone is asked about; to let them do less is not.
    let rules =
        |tests, remarks| json!({ "what": "set_rules", "fix_tests": tests, "fix_remarks": remarks });
    assert_eq!(
        change(&phone, "k3", false, rules(false, false)).await.0,
        200
    );
    assert_eq!(change(&phone, "k4", false, rules(false, true)).await.0, 409);
    assert_eq!(change(&phone, "k5", true, rules(false, true)).await.0, 200);
}

#[tokio::test]
async fn a_task_that_comes_back_is_written_changed_paused_and_removed() {
    let phone = Phone::on(MockClient::new()).await;
    let path = format!("{SHEET}/planned");
    let choices = phone.read("/api/new-task").await;
    let projects = choices["projects"].as_array().expect("projects");
    let project = projects.iter().find(|p| p["id"] == "honeypot");
    let runners = &project.expect("the project")["runners"];
    let runners = runners.as_array().expect("runners");
    let runner = |asks: bool| {
        let mut all = runners.iter();
        let one = all.find(|r| r["confirm"].is_null() != asks);
        one.expect("a runner").clone()
    };
    let save = |id: Value, runner: &Value, time: &str| {
        json!({
            "what": "save_repeat",
            "id": id,
            "revision": runner["revision"],
            "fields": {
                "title": "Update the libraries",
                "description": "",
                "runner": runner["id"],
                "every": "month",
                "day": 31,
                "time": time,
            },
        })
    };
    let before = ids(&phone.read(&path).await, "repeats");
    let safe = runner(false);
    assert_eq!(
        change(&phone, "k1", false, save(Value::Null, &safe, "25:00"))
            .await
            .0,
        400
    );
    assert_eq!(
        change(
            &phone,
            "k2",
            false,
            save(Value::Null, &runner(true), "9:00")
        )
        .await
        .0,
        409
    );
    assert_eq!(
        change(&phone, "k3", false, save(Value::Null, &safe, "09:00"))
            .await
            .0,
        200
    );
    let page = phone.read(&path).await;
    let new = ids(&page, "repeats")
        .into_iter()
        .find(|id| !before.contains(id));
    let new = new.expect("a new one");
    assert_eq!(
        change(&phone, "k4", false, save(json!(new), &safe, "18:30"))
            .await
            .0,
        200
    );
    let pause = json!({ "what": "pause_repeat", "id": new, "paused": true });
    assert_eq!(change(&phone, "k5", false, pause).await.0, 200);
    let page = phone.read(&path).await;
    let mut lines = page["repeats"].as_array().expect("repeats").iter();
    let line = lines.find(|line| line["id"] == json!(new)).expect("there");
    assert_eq!(line["paused"], true);
    assert_eq!(line["fields"]["time"], "18:30");
    assert_eq!(
        (&line["fields"]["every"], &line["fields"]["day"]),
        (&json!("month"), &json!(31))
    );
    let remove = json!({ "what": "remove_repeat", "id": new });
    assert_eq!(change(&phone, "k6", false, remove).await.0, 200);
    assert_eq!(ids(&phone.read(&path).await, "repeats"), before);
}
