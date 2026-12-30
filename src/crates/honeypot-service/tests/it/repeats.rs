//! The tasks that come back, and the work that goes on when the quota is back.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use honeypot_service::{Clock, ServiceConfig};
use jiff::{SignedDuration, Timestamp};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::*;

const REPEATS: &str = "/projects/demo/repeats";
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// A clock ahead of the real one, by as much as the test says.
fn ahead(config: &mut ServiceConfig) -> Arc<AtomicI64> {
    let seconds = Arc::new(AtomicI64::new(0));
    let read = Arc::clone(&seconds);
    config.clock = Clock::new(move || {
        let ahead = SignedDuration::from_secs(read.load(Ordering::SeqCst));
        Timestamp::now().checked_add(ahead).unwrap()
    });
    config.time_zone = jiff::tz::TimeZone::UTC;
    seconds
}

fn libraries(orchestration: &str) -> Value {
    json!({
        "title": "Update the libraries", "description": "All of them.",
        "orchestration": orchestration, "every": "day", "hour": 9, "minute": 0,
    })
}

/// The service, with the project added.
async fn started(config: ServiceConfig) -> Running {
    let service = Running::start(config);
    service.post("/projects", json!({ "id": PROJECT })).await;
    service
}

async fn only(service: &Running) -> Value {
    service.get(REPEATS).await["repeats"][0].clone()
}

async fn until(service: &Running, what: &str, is: impl Fn(&Value) -> bool) -> Value {
    wait_for(what, || async {
        let one = only(service).await;
        is(&one).then_some(one)
    })
    .await
}

async fn tasks(service: &Running) -> usize {
    let all = service.get("/projects/demo/tasks").await;
    let list = all.as_array().or_else(|| all["tasks"].as_array());
    list.unwrap().len()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_comes_back_once_the_one_before_is_over() {
    let env = Env::no_repo();
    let mut config = env.config();
    let clock = ahead(&mut config);
    let service = started(config).await;
    service.post(REPEATS, libraries(ORCHESTRATION)).await;
    let one = only(&service).await;
    assert_eq!(one["paused"], false, "{one}");
    assert_eq!(one.get("last_task"), None, "{one}");
    let id = one["id"].as_str().unwrap().to_owned();

    // Three days later: the missed dates count for one.
    clock.store(3 * DAY, Ordering::SeqCst);
    let one = until(&service, "the first task", |r| r["last"] == "to_review").await;
    let first = one["last_task"].clone();
    assert_eq!(tasks(&service).await, 1);
    let task = service
        .get(&format!("/tasks/{}", first.as_str().unwrap()))
        .await;
    assert_eq!(task["title"], "Update the libraries");

    // Still open: the date is skipped, and a click is refused.
    clock.store(4 * DAY, Ordering::SeqCst);
    let one = until(&service, "the skipped date", |r| {
        r["trouble"] != Value::Null
    })
    .await;
    assert_eq!(one["trouble"]["why"], "still_open", "{one}");
    assert_eq!(one["last_task"], first);
    let start = format!("{REPEATS}/{id}/start");
    let (status, error) = service.call(Method::POST, &start, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "repeat_still_open");
    assert_eq!(tasks(&service).await, 1);

    // Paused, it lets its dates pass; started again, it waits for the next one.
    service
        .call(Method::POST, &format!("{REPEATS}/{id}/pause"), None)
        .await;
    assert_eq!(only(&service).await["paused"], true);
    service
        .call(Method::POST, &format!("{REPEATS}/{id}/resume"), None)
        .await;
    let one = only(&service).await;
    assert_eq!(
        (&one["paused"], &one["trouble"]),
        (&json!(false), &Value::Null)
    );

    let edited = json!({
        "title": "Read the alerts", "orchestration": ORCHESTRATION,
        "every": "week", "day": 1, "hour": 8, "minute": 30,
    });
    let one_path = format!("{REPEATS}/{id}");
    let (status, _) = service.call(Method::PUT, &one_path, Some(edited)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let one = only(&service).await;
    assert_eq!(
        (&one["title"], &one["every"]),
        (&json!("Read the alerts"), &json!("week"))
    );
    let (status, _) = service.call(Method::DELETE, &one_path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(service.get(REPEATS).await["repeats"], json!([]));
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_can_never_start_is_refused_then_paused() {
    let env = Env::no_repo();
    let mut config = env.config();
    let clock = ahead(&mut config);
    let service = started(config).await;
    for (body, code) in [
        (libraries("nope"), "unknown_orchestration"),
        (
            json!({ "title": " ", "orchestration": ORCHESTRATION, "every": "day", "hour": 9, "minute": 0 }),
            "empty_title",
        ),
        (
            json!({ "title": "T", "orchestration": ORCHESTRATION, "every": "day", "hour": 25, "minute": 0 }),
            "invalid_repeat_time",
        ),
    ] {
        let (_, error) = service.call(Method::POST, REPEATS, Some(body)).await;
        assert_eq!(error["error"]["code"], code, "{error}");
    }

    service.post(REPEATS, libraries(ORCHESTRATION)).await;
    let recipe = env
        .root
        .join(format!("orchestrations/{ORCHESTRATION}.yaml"));
    std::fs::remove_file(recipe).unwrap();
    service.post("/catalog/reload", json!({})).await;
    for failures in 1..=3 {
        clock.store(failures * DAY, Ordering::SeqCst);
        let one = until(&service, "the refusal", |r| r["failures"] == failures).await;
        assert_eq!(one["trouble"]["code"], "unknown_orchestration", "{one}");
        assert_eq!(one["paused"], failures == 3);
    }
    assert_eq!(tasks(&service).await, 0, "nothing is left behind");
    service.shutdown();
}

/// An account used up until in an hour.
fn empty_script() -> String {
    let reset = Timestamp::now()
        .checked_add(SignedDuration::from_secs(HOUR))
        .unwrap();
    format!(
        r#"
limits:
  whole: true
  windows:
    - {{ id: five_hour, minutes: 300, used: 100, resets_at: "{reset}" }}
turns:
  - events:
      - {{ type: message, text: "Starting." }}
      - {{ type: quota_exhausted }}
"#
    )
}

async fn sessions(service: &Running, execution: &str) -> usize {
    let events = service
        .get(&format!("/executions/{execution}/events"))
        .await;
    events.to_string().matches("quota_paused").count()
        + events.to_string().matches("paused_quota").count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_work_goes_on_by_itself_when_the_quota_is_back() {
    let env = Env::no_repo();
    let mut config = env.config_with_script(&empty_script());
    let clock = ahead(&mut config);
    let service = Running::start(config);
    super::accounts::read(&service).await;
    let task = service.new_task("Runs dry").await;
    let execution = service.run(&task).await;
    service.wait_for_status(&execution, "paused_quota").await;
    let paused = sessions(&service, &execution).await;
    assert!(paused > 0);

    // Asked again before the reset, or when the user does not want it: nothing moves.
    let refresh = async || {
        service.call(Method::POST, "/accounts/refresh", None).await;
        super::accounts::read(&service).await;
    };
    refresh().await;
    let on = |on: bool| json!({ "on": on });
    let setting = "/settings/resume-on-reset";
    service.call(Method::PUT, setting, Some(on(false))).await;
    assert_eq!(service.get(REPEATS).await["resume_on_reset"], false);
    clock.store(2 * HOUR, Ordering::SeqCst);
    refresh().await;
    assert_eq!(sessions(&service, &execution).await, paused);

    service.call(Method::PUT, setting, Some(on(true))).await;
    refresh().await;
    wait_for("the agent to try again", || async {
        (sessions(&service, &execution).await > paused).then_some(())
    })
    .await;
    service.shutdown();
}
