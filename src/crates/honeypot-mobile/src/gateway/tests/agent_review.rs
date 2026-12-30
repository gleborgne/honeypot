//! The review by an agent: asked, stopped, decided, and what a phone cannot name.

use honeypot_client::board::BoardClient;
use honeypot_client::mock::MockAgentReview;
use honeypot_core::HarnessKind;
use honeypot_core::roles::RoleModel;

use super::*;

const REVIEW: &str = "/api/tasks/t-intervenants/review";
const STOP: &str = "/api/tasks/t-intervenants/review/stop";
const DECIDE: &str = "/api/tasks/t-intervenants/review/remarks";

async fn site(case: MockAgentReview) -> (Site, String) {
    on(MockClient::new().with_agent_review(case)).await
}

async fn on(client: MockClient) -> (Site, String) {
    let site = Site::on(Devices::in_memory(), client);
    let pass = site.phone("Phone").await;
    (site, pass)
}

async fn view(site: &Site, pass: &str) -> Value {
    let reply = site.read(REVIEW, pass).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    reply.json()
}

async fn entry(site: &Site, pass: &str) -> Value {
    let reply = site.read(&format!("{REVIEW}/entry"), pass).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    // The page asks for the line only when the task says there may be one.
    let task = site.read("/api/tasks/t-intervenants", pass).await.json();
    assert!(reply.json().is_null() || task["has_review_entry"] == true);
    reply.json()
}

fn decide(view: &Value, key: &str, action: &str, remarks: Value) -> Value {
    json!({
        "key": key,
        "review": view["opinion"]["review"],
        "remarks": remarks,
        "action": action,
    })
}

#[tokio::test]
async fn a_review_is_asked_once_and_stopped() {
    let (site, pass) = site(MockAgentReview::Ask).await;
    let ask = &entry(&site, &pass).await["ask"];
    assert_eq!(ask["label"], "Ask for a review", "{ask}");
    let before = view(&site, &pass).await;
    let form = &before["form"];
    assert_eq!(form["scopes"][0]["detail"], "12 files", "{form}");
    assert_eq!(form["scopes"][1]["scope"], "last_batch");
    assert!(form["models"][0]["cost"].is_string());
    let model = form["models"].as_array().expect("models").last();
    let model = &model.expect("one")["id"];

    let body = json!({ "key": "a", "readers": [model], "scope": "all", "instructions": "Look at the accents." });
    for _ in 0..2 {
        let reply = site.write(REVIEW, &pass, body.clone()).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    }
    let running = view(&site, &pass).await;
    assert!(running["form"].is_null(), "{running}");
    let bar = &running["running"]["bar"];
    assert!(bar["text"].as_str().expect("text").contains("Reviewer"));
    let task = site.client.board_task(&"t-intervenants".into());
    let review = task.expect("the task").agent_review.expect("a review");
    assert_eq!(review.instructions.as_deref(), Some("Look at the accents."));

    // Another phone that still showed the form is told, not refused.
    let late = json!({ "key": "b", "readers": [], "scope": "all" });
    let late = site.write(REVIEW, &pass, late).await;
    assert_eq!(late.refusal(), refused(409, "already_answered"));

    let stop = |key: &str, review: &Value| {
        let body = json!({ "key": key, "review": review });
        site.write(STOP, &pass, body)
    };
    let other = stop("c", &json!("exec-other")).await;
    assert_eq!(other.refusal(), refused(409, "state_changed"));
    assert_eq!(stop("d", &bar["review"]).await.status, StatusCode::OK);
    assert!(view(&site, &pass).await["running"].is_null());
}

#[tokio::test]
async fn only_what_is_offered_can_be_asked() {
    let (site, pass) = site(MockAgentReview::Ask).await;
    let model = json!({ "key": "a", "readers": ["codex|made-up|"], "scope": "all" });
    let reply = site.write(REVIEW, &pass, model).await;
    assert_eq!(reply.refusal(), refused(409, "state_changed"));
    for body in [
        json!({ "key": "b", "scope": "all", "path": "C:/" }),
        json!({ "key": "c", "scope": "everything" }),
    ] {
        let reply = site.write(REVIEW, &pass, body).await;
        assert_eq!(reply.refusal(), refused(400, "bad_request"));
    }
    let long = json!({ "key": "d", "scope": "all", "readers": ["x".repeat(70_000)] });
    let reply = site.write(REVIEW, &pass, long).await;
    assert_eq!(reply.refusal(), refused(413, "too_large"));
}

#[tokio::test]
async fn a_failed_review_starts_again_on_the_same_files() {
    let (site, pass) = site(MockAgentReview::Failed).await;
    let entry = entry(&site, &pass).await;
    let why = entry["failed"].as_str().expect("why");
    assert!(why.starts_with("The review failed: "), "{why}");
    assert_eq!(entry["ask"]["label"], "Start the review again");
    let body = json!({ "key": "a", "scope": entry["ask"]["again"] });
    let reply = site.write(REVIEW, &pass, body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    assert!(view(&site, &pass).await["running"].is_object());
}

/// On the agent it failed on, not on the usual one; when that agent is gone, the human chooses.
#[tokio::test]
async fn a_failed_review_starts_again_on_its_agent() {
    let model = |name: &str| RoleModel {
        harness: HarnessKind::Claude,
        model: Some(name.into()),
        effort: None,
    };
    let (site, pass) = on(MockClient::new().with_failed_review_on(model("sonnet"))).await;
    let ask = entry(&site, &pass).await["ask"].clone();
    let body = json!({ "key": "a", "readers": ask["readers"], "scope": ask["again"] });
    let reply = site.write(REVIEW, &pass, body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
    let task = site.client.board_task(&"t-intervenants".into());
    let review = task.expect("the task").agent_review.expect("a review");
    assert!(review.is_running());
    assert_eq!(review.agent, model("sonnet"));

    let gone = RoleModel {
        harness: HarnessKind::Opencode,
        ..model("gone")
    };
    let (site, pass) = on(MockClient::new().with_failed_review_on(gone)).await;
    let ask = entry(&site, &pass).await["ask"].clone();
    assert_eq!(ask["label"], "Start the review again");
    assert_eq!((&ask["again"], &ask["readers"]), (&json!(null), &json!([])));
    let page = view(&site, &pass).await;
    assert!(
        page["failed"].is_string() && page["form"].is_object(),
        "{page}"
    );
}

#[tokio::test]
async fn the_remarks_are_decided_once() {
    let (site, pass) = site(MockAgentReview::Done).await;
    let before = view(&site, &pass).await;
    let opinion = &before["opinion"];
    let ticked: Vec<_> = (opinion["remarks"].as_array().expect("remarks").iter())
        .map(|remark| remark["ticked"] == true)
        .collect();
    assert_eq!(ticked, [true, true, false], "{opinion}");
    assert_eq!(opinion["decide"]["fix"][2], "Have 2 remarks fixed");
    let send = |body: Value| site.write(DECIDE, &pass, body);

    let dismiss = |key: &str, reason: &str| {
        let mut body = decide(&before, key, "dismiss", json!([3]));
        body["reason"] = json!(reason);
        body
    };
    let done = send(dismiss("a", "translated with the texts")).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.json());
    let again = send(dismiss("a", "translated with the texts")).await;
    assert_eq!(again.json(), done.json());
    assert_eq!(done.json()["text"], "1 remark dismissed.");
    // Decided already, from the PC or another phone: it is said.
    let late = send(dismiss("b", "")).await;
    assert_eq!(late.refusal(), refused(409, "already_answered"));
    let after = view(&site, &pass).await;
    let became = &after["opinion"]["remarks"][2]["became"]["text"];
    assert_eq!(became, "Dismissed: translated with the texts");

    let keep = send(decide(&before, "c", "keep", json!([2]))).await;
    assert_eq!(keep.status, StatusCode::OK, "{}", keep.json());
    let mut fix = decide(&before, "d", "fix", json!([1]));
    if after["opinion"]["decide"]["confirm"].is_object() {
        let asked = send(fix.clone()).await;
        assert_eq!(asked.refusal(), refused(409, "confirmation_required"));
    }
    fix["confirmed"] = json!(true);
    fix["key"] = json!("e");
    let fixed = send(fix).await;
    assert_eq!(fixed.status, StatusCode::OK, "{}", fixed.json());
}

#[tokio::test]
async fn a_decision_is_about_the_remarks_on_the_screen() {
    let (site, pass) = site(MockAgentReview::Done).await;
    let shown = view(&site, &pass).await;
    let send = |body: Value| site.write(DECIDE, &pass, body);
    for (at, remarks) in [json!([]), json!([9]), json!([1, 1])]
        .into_iter()
        .enumerate()
    {
        let body = decide(&shown, &format!("k{at}"), "keep", remarks);
        assert_eq!(send(body).await.refusal(), refused(400, "bad_request"));
    }
    let mut body = decide(&shown, "r", "keep", json!([1]));
    body["reason"] = json!("why");
    assert_eq!(send(body).await.refusal(), refused(400, "bad_request"));
    let mut body = decide(&shown, "o", "keep", json!([1]));
    body["review"] = json!("exec-of-another-task");
    assert_eq!(send(body).await.refusal(), refused(409, "state_changed"));
}

#[tokio::test]
async fn the_code_of_a_remark_is_found_by_its_number() {
    let (site, pass) = site(MockAgentReview::Done).await;
    for (remark, path) in [
        (1, "inwink-front/src/search.ts"),
        (2, "inwink-front/src/Speakers.tsx"),
    ] {
        let code = site.read(&format!("{REVIEW}/code/{remark}"), &pass).await;
        assert_eq!(code.status, StatusCode::OK, "{}", code.json());
        let code = code.json();
        let files = code["diff"]["files"].as_array().expect("files");
        assert_eq!(files.len(), 1, "{code}");
        assert_eq!(files[0]["path"], path);
        assert!(code["at"].is_number(), "{code}");
    }
    for remark in ["9", "0", "src%2Fsearch.ts", "..%2F..%2Fsecret"] {
        let reply = site.read(&format!("{REVIEW}/code/{remark}"), &pass).await;
        assert!(reply.status.is_client_error(), "{remark}");
        assert_ne!(reply.refusal(), refused(409, "place_gone"), "{remark}");
    }
    // A task without a review has none to show.
    let other = site.read("/api/tasks/t-vague/review/code/1", &pass).await;
    assert_eq!(other.refusal(), refused(404, "not_found"));
}
