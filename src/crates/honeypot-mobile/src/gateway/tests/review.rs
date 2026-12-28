//! The guided review: what its screens show, what it sends, and what it refuses.

use honeypot_client::mock::MockGuide;
use honeypot_client::points::PointsClient;
use honeypot_client::{BoardClient, ServiceClient};

use super::*;

const REVIEW: &str = "/api/requests/req-menu/review";

async fn site(case: MockGuide) -> (Site, String) {
    let site = Site::on(Devices::in_memory(), MockClient::new().with_guide(case));
    let pass = site.phone("Phone").await;
    (site, pass)
}

async fn view(site: &Site, pass: &str) -> Value {
    let reply = site.read(REVIEW, pass).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    reply.json()
}

/// An answer to the review as `view` shows it.
fn answer(view: &Value, key: &str, message: &str) -> Value {
    json!({
        "key": key,
        "seen": view["seen"],
        "revision": view["draft"]["revision"],
        "documents": view["documents"],
        "message": message,
        "confirmed": true,
    })
}

async fn send_to(site: &Site, pass: &str, what: &str, body: Value) -> Value {
    let reply = site.write(&format!("{REVIEW}/{what}"), pass, body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    reply.json()
}

fn ways(answer: &Value) -> Vec<&str> {
    let ways = answer["refused"]["ways"].as_array();
    let ways = ways
        .unwrap_or_else(|| panic!("not refused: {answer}"))
        .iter();
    ways.filter_map(|way| way["way"].as_str()).collect()
}

/// The screen of the first request still to review.
fn to_check(view: &Value) -> &Value {
    let mut pages = view["pages"].as_array().expect("pages").iter();
    pages.find(|page| page["state"] == "to_check").expect("one")
}

fn page_of(view: &Value, point: u64) -> &Value {
    let mut pages = view["pages"].as_array().expect("pages").iter();
    pages.find(|page| page["point"] == point).expect("a page")
}

#[tokio::test]
async fn a_review_is_read_request_by_request() {
    let (site, pass) = site(MockGuide::First).await;
    let request = site.read("/api/requests/req-menu", &pass).await.json();
    assert_eq!(request["guided"], true, "{request}");
    // Its report said the points only, which the guide shows itself.
    assert!(request["result"].is_null(), "{request}");
    let view = view(&site, &pass).await;
    assert_eq!(view["pages"].as_array().map(Vec::len), Some(4), "{view}");
    assert!(view["batch"]["title"].is_string());
    let first = to_check(&view);
    assert!(first["progress"]["text"].is_string(), "{first}");
    assert_eq!(first["buttons"][0]["kind"], "good");
    assert_eq!(first["buttons"][1]["kind"], "redo");
    assert!(first["form"]["placeholder"].is_string());
    let point = first["point"].as_u64().expect("a point");
    let diff = site
        .read(&format!("{REVIEW}/diff/{point}"), &pass)
        .await
        .json();
    assert!(
        !diff["files"].as_array().expect("files").is_empty(),
        "{diff}"
    );
    for what in ["999", "0", "other"] {
        let reply = site.read(&format!("{REVIEW}/diff/{what}"), &pass).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{what}");
    }
    // Another kind of request has no such screens.
    let reply = site.read("/api/requests/req-perm/review", &pass).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn what_is_said_of_a_request_counts_in_the_review() {
    let (site, pass) = site(MockGuide::First).await;
    let before = view(&site, &pass).await;
    let page = to_check(&before);
    let point = page["point"].as_u64().expect("a point");
    let judge = format!("/api/tasks/t-menu/points/{point}/judge");
    let good = json!({ "key": "g", "good": true, "seen": before["seen"] });
    let done = site.write(&judge, &pass, good).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.json());
    let after = view(&site, &pass).await;
    let page = page_of(&after, point);
    assert_eq!(page["state"], "good", "{page}");
    assert!(page["opinion"]["text"].is_string());
}

#[tokio::test]
async fn the_message_is_kept_and_the_corrections_leave_once() {
    let (site, pass) = site(MockGuide::Redo).await;
    let before = view(&site, &pass).await;
    let revision = before["draft"]["revision"].as_u64().expect("a revision");
    let draft = json!({ "message": "Also the title", "revision": revision });
    let saved = send_to(&site, &pass, "draft", draft).await;
    assert!(saved["conflict"].is_null(), "{saved}");
    // Written over an older draft: the human chooses.
    let older = json!({ "message": "Something else", "revision": revision });
    let saved = send_to(&site, &pass, "draft", older).await;
    assert_eq!(saved["conflict"]["message"], "Also the title", "{saved}");

    // Emptied over what another device wrote: asked too, and nothing is lost.
    let emptied = json!({ "message": "", "revision": revision });
    let saved = send_to(&site, &pass, "draft", emptied).await;
    assert_eq!(saved["conflict"]["message"], "Also the title", "{saved}");
    assert!(saved["conflict"]["keep"].is_string(), "{saved}");

    // The words of an older draft: nothing leaves.
    let older = answer(&before, "a", "Also the title");
    let stale = send_to(&site, &pass, "corrections", older).await;
    assert_eq!(ways(&stale), ["take_other", "keep_mine"], "{stale}");
    let now = view(&site, &pass).await;
    assert_eq!(now["draft"]["message"], "Also the title");

    let body = answer(&now, "b", "Also the title");
    let done = send_to(&site, &pass, "corrections", body.clone()).await;
    assert_eq!(done["done"]["task"]["id"], "t-menu", "{done}");
    // The same tap twice is one answer.
    assert_eq!(send_to(&site, &pass, "corrections", body).await, done);
    let gone = site.read(REVIEW, &pass).await;
    assert_eq!(gone.status, StatusCode::CONFLICT, "{}", gone.json());
}

#[tokio::test]
async fn open_points_can_be_marked_done_on_the_phone() {
    let (site, pass) = site(MockGuide::Approve).await;
    let view = view(&site, &pass).await;
    let choices = view["open"]["choices"].as_array().expect("choices");
    assert_eq!(choices.len(), 4, "{view}");
    assert!(choices.iter().any(|line| line["choice"] == "mark_done"));
    let plain = answer(&view, "a", "");
    let refused = send_to(&site, &pass, "approve", plain).await;
    assert_eq!(ways(&refused), ["choose"], "{refused}");
    assert!(refused["refused"]["open"]["title"].is_string());
    let mut chosen = answer(&view, "b", "");
    chosen["open"] = json!("mark_done");
    let done = send_to(&site, &pass, "approve", chosen).await;
    assert_eq!(
        done["done"]["text"],
        "It is approved. Point 16 is accepted."
    );
    let task = site.client.board_task(&"t-menu".into()).unwrap();
    assert_eq!(
        task.points.iter().find(|p| p.number == 16).unwrap().state,
        honeypot_core::projection::PointState::Good
    );
}

/// The choice sheet does not show the message: it does not leave when points are sent back.
#[tokio::test]
async fn points_sent_back_leave_the_message_in_the_draft() {
    let (site, pass) = site(MockGuide::Approve).await;
    let before = view(&site, &pass).await;
    let revision = before["draft"]["revision"].as_u64().expect("a revision");
    let draft = json!({ "message": "Between us", "revision": revision });
    let saved = send_to(&site, &pass, "draft", draft).await;
    let mut body = answer(&before, "a", "Between us");
    body["revision"] = saved["revision"].clone();
    body["open"] = json!("send_back");
    let done = send_to(&site, &pass, "approve", body).await;
    assert_eq!(done["done"]["task"]["id"], "t-menu", "{done}");
    let task = "t-menu".into();
    let kept = site.client.review_draft(&task).expect("the draft");
    assert_eq!(kept.message, "Between us");
}

/// Everything was settled on the PC while the choices were on the phone.
#[tokio::test]
async fn sending_back_points_already_settled_approves_nothing() {
    for choice in ["send_back", "new_task", "mark_done"] {
        let (site, pass) = site(MockGuide::Approve).await;
        let shown = view(&site, &pass).await;
        let task = "t-menu".into();
        for point in site.client.board_task(&task).expect("the task").points {
            // Those already closed refuse it, which changes nothing.
            let _ = site.client.drop_point(&task, point.id, None);
        }
        let now = view(&site, &pass).await;
        assert!(now["open"].is_null(), "{now}");
        let mut body = answer(&shown, "a", "");
        body["open"] = json!(choice);
        let refused = send_to(&site, &pass, "approve", body).await;
        assert_eq!(ways(&refused), ["look"], "{refused}");
        assert!(refused["refused"]["text"].is_string(), "{refused}");
        let still = site.client.inbox().expect("inbox");
        assert!(still.iter().any(|d| d.id.as_str() == "req-menu"));
        // Accepting what is open, when nothing is, is still approving.
        let mut body = answer(&now, "b", "");
        body["open"] = json!("accept");
        let done = send_to(&site, &pass, "approve", body).await;
        assert!(done["done"]["text"].is_string(), "{done}");
    }
}

/// The buttons of a request are those of its screen, which are not those of the list.
#[tokio::test]
async fn a_button_of_the_review_is_checked_against_the_review() {
    let (site, pass) = site(MockGuide::Redo).await;
    let shown = view(&site, &pass).await;
    let mut tried = 0;
    for page in shown["pages"].as_array().expect("pages") {
        let point = page["point"].as_u64().expect("a point");
        let gestures = ["main", "menu", "buttons"].map(|part| page[part].as_array());
        let mut offered = gestures.into_iter().flatten().flatten();
        let good = offered.any(|gesture| gesture["kind"] == "good");
        let (fresh, pass) = self::site(MockGuide::Redo).await;
        let path = format!("/api/tasks/t-menu/points/{point}/judge");
        let body = json!({ "key": "g", "good": true, "request": "req-menu" });
        let reply = fresh.write(&path, &pass, body).await;
        assert_eq!(reply.status == StatusCode::OK, good, "{page}");
        tried += usize::from(good);
        // A review of another task says nothing of this point.
        let body = json!({ "key": "h", "good": true, "request": "req-diff" });
        let reply = fresh.write(&path, &pass, body).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.json());
    }
    assert!(tried > 0, "{shown}");
}

#[tokio::test]
async fn code_that_moves_under_an_answer_is_said_with_its_ways_out() {
    for what in ["approve", "corrections"] {
        let case = match what {
            "approve" => MockGuide::Approve,
            _ => MockGuide::Redo,
        };
        let (site, pass) = site(case).await;
        let shown = view(&site, &pass).await;
        let sent = |key: &str| {
            let mut body = answer(&shown, key, "");
            if what == "approve" {
                body["open"] = json!("accept");
            }
            body
        };
        // The gateway read the code as the phone knows it; the service finds it changed.
        site.client.move_code();
        let refused = send_to(&site, &pass, what, sent("a")).await;
        assert_eq!(ways(&refused), ["look", "send_anyway"], "{refused}");
        assert!(refused["refused"]["text"].is_string(), "{refused}");
        assert!(refused["done"].is_null(), "{refused}");
        // Nothing was answered: the review waits, and "anyway" is another answer.
        let still = view(&site, &pass).await;
        assert_eq!(still["draft"]["revision"], shown["draft"]["revision"]);
        let done = send_to(&site, &pass, what, sent("b")).await;
        assert!(done["done"]["text"].is_string(), "{done}");
    }
}

#[tokio::test]
async fn lost_code_and_a_review_without_points_are_said() {
    let (gone, pass) = site(MockGuide::Gone).await;
    let read = view(&gone, &pass).await;
    let page = page_of(&read, 14);
    assert!(!page["code"]["notes"].as_array().expect("notes").is_empty());
    assert!(page["code"]["open"].is_null(), "{page}");

    let (bare, pass) = site(MockGuide::WithoutPoints).await;
    let request = bare.read("/api/requests/req-menu", &pass).await.json();
    assert_eq!(request["guided"], true, "{request}");
    let read = view(&bare, &pass).await;
    assert!(read["requests"].is_null());
    let class = read["parts"][0]["class"].as_str().expect("a part");
    let diff = bare.read(&format!("{REVIEW}/diff/{class}"), &pass).await;
    assert_eq!(diff.status, StatusCode::OK, "{}", diff.json());
}

#[tokio::test]
async fn an_answer_has_a_size_and_only_known_fields() {
    let (site, pass) = site(MockGuide::First).await;
    let long = json!({ "message": "x".repeat(70 * 1024), "revision": 0 });
    let reply = site.write(&format!("{REVIEW}/draft"), &pass, long).await;
    assert_eq!(reply.refusal(), refused(413, "too_large"));
    for what in ["draft", "approve", "corrections"] {
        let body = json!({ "key": "k", "revision": 0, "message": "", "rollback": true });
        let reply = site.write(&format!("{REVIEW}/{what}"), &pass, body).await;
        assert_eq!(reply.refusal(), refused(400, "bad_request"), "{what}");
    }
}
