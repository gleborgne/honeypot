//! The accounts of the harnesses and what is left of them (spec §14), with a fake harness.

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::{Env, Running, wait_for};

/// Says 73 % when asked, then 91 % during its turn.
const GAUGE_SCRIPT: &str = r#"
limits:
  whole: true
  windows:
    - { id: five_hour, minutes: 300, used: 73, resets_at: "2099-01-01T08:00:00Z" }
    - { id: week, minutes: 10080, used: 12, resets_at: "2099-01-05T08:00:00Z" }
turns:
  - events:
      - type: limits
        report:
          windows:
            - { id: five_hour, used: 91 }
      - { type: tool_call, id: t1, name: write_artifact, input: { name: plan.md, content: "1. Print hello" } }
"#;

/// The accounts once every level was asked.
pub async fn read(service: &Running) -> Value {
    wait_for("the levels", || async {
        let view = service.get("/accounts").await;
        let asked = view["refreshing"] == false && view["harnesses"] != json!([]);
        asked.then_some(view)
    })
    .await
}

fn used(view: &Value) -> Vec<Value> {
    let windows = view["harnesses"][0]["accounts"][0]["windows"].as_array();
    windows.unwrap().iter().map(|w| w["used"].clone()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_levels_are_asked_at_start_and_follow_the_agents() {
    let env = Env::no_repo();
    let service = Running::start(env.config_with_script(GAUGE_SCRIPT));
    let view = read(&service).await;
    assert_eq!(view["warn_from"], 80);
    assert_eq!(view["harnesses"][0]["harness"], "fake");
    let account = &view["harnesses"][0]["accounts"][0];
    assert_eq!(account["quota"], "fake");
    assert_eq!(account["gauge"], "read");
    assert_eq!(account["is_default"], true);
    assert_eq!(used(&view), [73, 12]);

    let task = service.new_task("Say hello").await;
    service.run(&task).await;
    let view = wait_for("the level of the turn", || async {
        let view = service.get("/accounts").await;
        (used(&view)[0] == 91).then_some(view)
    })
    .await;
    // The window the agent did not speak of stays, and so does the reset.
    let windows = &view["harnesses"][0]["accounts"][0]["windows"];
    assert_eq!(used(&view), [91, 12]);
    assert_eq!(windows[0]["resets_at"], "2099-01-01T08:00:00Z");

    // Asked again by the person.
    let (status, _) = service.call(Method::POST, "/accounts/refresh", None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(used(&read(&service).await), [73, 12]);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_warning_stays_closed_after_a_restart() {
    let env = Env::no_repo();
    let service = Running::start(env.config_with_script(GAUGE_SCRIPT));
    let view = read(&service).await;
    let limit = view["harnesses"][0]["accounts"][0]["windows"][0].clone();
    let reading: honeypot_core::LimitReading = serde_json::from_value(limit).unwrap();
    let body = json!({ "quota": "fake", "periods": [reading.period(), "unknown"] });
    let view = service.post("/accounts/warnings/close", body).await;
    let seen = json!([reading.period()]);
    assert_eq!(view["harnesses"][0]["accounts"][0]["seen"], seen);
    service.shutdown();

    let service = Running::start(env.config_with_script(GAUGE_SCRIPT));
    let view = read(&service).await;
    assert_eq!(view["harnesses"][0]["accounts"][0]["seen"], seen);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_share_that_warns_is_a_setting() {
    let env = Env::no_repo();
    let service = env.start();
    let mut settings = service.get("/settings").await["settings"].clone();
    assert_eq!(settings["limits_warn_from"], 80);
    settings["limits_warn_from"] = json!(65);
    let (status, _) = service
        .call(Method::PUT, "/settings", Some(settings.clone()))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(service.get("/accounts").await["warn_from"], 65);

    settings["limits_warn_from"] = json!(0);
    let (status, error) = service.call(Method::PUT, "/settings", Some(settings)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "invalid_limits_warn_from");
    service.shutdown();
    // Kept for the next start.
    let service = env.start();
    assert_eq!(service.get("/accounts").await["warn_from"], 65);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_harness_this_machine_does_not_have_is_not_listed() {
    let env = Env::no_repo();
    let service = env.start();
    wait_for("the end of the questions", || async {
        let view = service.get("/accounts").await;
        (view["refreshing"] == false).then_some(())
    })
    .await;
    assert_eq!(service.get("/accounts").await["harnesses"], json!([]));
    service.shutdown();
}
