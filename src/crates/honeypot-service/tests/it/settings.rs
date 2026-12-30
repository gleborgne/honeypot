//! Machine settings (`GET/PUT /settings`), harness health and `POST /shutdown`.

use crate::common::{Env, Running, TIMEOUT};
use honeypot_service::RootSource;
use honeypot_store::MachineSettings;
use reqwest::{Method, StatusCode};
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn settings_round_trip_and_apply_limits() {
    let env = Env::no_repo();
    let service = env.start();

    let view = service.get("/settings").await;
    assert_eq!(view["settings"]["notifications"]["approval"], true);
    assert_eq!(view["settings"]["long_wait_minutes"], 15);
    assert_eq!(view["root_source"], "override");
    assert_eq!(view["restart_required"], false);
    assert_eq!(
        view["data_dir"].as_str().unwrap(),
        env.layout.root().to_str().unwrap()
    );

    let mut settings = view["settings"].clone();
    settings["language"] = json!("fr");
    settings["notifications"]["finished"] = json!(false);
    settings["harness_limits"] = json!({ "total": 3, "per_harness": { "fake": 2 } });
    let (status, saved) = service.call(Method::PUT, "/settings", Some(settings)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["settings"]["language"], "fr");

    // Written to the data folder, read back by GET.
    let on_disk = MachineSettings::load(&env.layout).unwrap();
    assert_eq!(on_disk.language.as_deref(), Some("fr"));
    assert!(!on_disk.notifications.finished);
    assert_eq!(service.get("/settings").await["settings"]["language"], "fr");

    // Limits are live in the scheduler.
    let harnesses = service.get("/harnesses").await;
    assert_eq!(harnesses["total_limit"], 3, "{harnesses}");
    assert!(harnesses.get("health").is_none());
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn invalid_settings_are_rejected_with_a_code() {
    let env = Env::no_repo();
    let service = env.start();
    let base = service.get("/settings").await["settings"].clone();

    let cases = [
        ("language", json!("de"), "invalid_language"),
        ("long_wait_minutes", json!(0), "invalid_long_wait"),
        (
            "harness_limits",
            json!({ "per_harness": { "gpt": 1 } }),
            "unknown_limit_harness",
        ),
        ("harness_limits", json!({ "total": 0 }), "invalid_limit"),
        (
            "root",
            json!(env.tmp.path().join("missing").to_str().unwrap()),
            "root_not_found",
        ),
    ];
    for (field, value, code) in cases {
        let mut body = base.clone();
        body[field] = value;
        let (status, error) = service.call(Method::PUT, "/settings", Some(body)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{field}: {error}");
        assert_eq!(error["error"]["code"], code);
    }
    assert!(!env.layout.settings_file().exists());
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_root_asks_for_a_restart_and_limits_load_at_startup() {
    let env = Env::no_repo();
    let saved = MachineSettings {
        root: Some(env.root.clone()),
        harness_limits: honeypot_store::HarnessLimits {
            total: Some(5),
            ..Default::default()
        },
        ..MachineSettings::default()
    };
    saved.save(&env.layout).unwrap();
    let mut config = env.config();
    config.root_source = RootSource::Settings;
    let service = Running::start(config);

    assert_eq!(service.get("/harnesses").await["total_limit"], 5);
    let view = service.get("/settings").await;
    assert_eq!(view["root_source"], "settings");
    assert_eq!(view["restart_required"], false);

    let other = env.tmp.path().join("other-root");
    honeypot_config::scaffold_root(&other).unwrap();
    let mut body = view["settings"].clone();
    body["root"] = json!(other.to_str().unwrap());
    let (status, view) = service.call(Method::PUT, "/settings", Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["restart_required"], true);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shutdown_stops_the_api() {
    let env = Env::no_repo();
    let service = env.start();
    let (status, _) = service
        .call(Method::POST, "/shutdown", Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::OK);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let url = format!("http://{}/health", service.addr);
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        if client.get(&url).send().await.is_err() {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "still answering");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_that_cannot_be_read_is_not_replaced() {
    let env = Env::no_repo();
    let service = env.start();
    let settings = service.get("/settings").await["settings"].clone();
    // A comma too many: the doors of the phones are still in there.
    let broken = r#"{ "mobile": { "lan": true }, }"#;
    std::fs::write(env.layout.settings_file(), broken).unwrap();
    let (status, body) = service.call(Method::PUT, "/settings", Some(settings)).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    let left = std::fs::read_to_string(env.layout.settings_file()).unwrap();
    assert_eq!(left, broken);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn harness_health_on_demand() {
    let env = Env::no_repo();
    let service = env.start();
    let harnesses = service.get("/harnesses?check=true").await;
    let health = harnesses["health"].as_array().unwrap();
    let names: Vec<&str> = health
        .iter()
        .map(|h| h["harness"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["claude", "codex", "antigravity", "opencode", "pi"]);
    for h in health {
        assert!(h["installed"].is_boolean(), "{h}");
        assert!(h["program"].is_string(), "{h}");
    }
    service.shutdown();
}
