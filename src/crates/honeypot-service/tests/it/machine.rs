//! What a service says of its machine (`GET /info`).

use crate::common::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_keeps_its_id_across_restarts() {
    let env = Env::no_repo();
    let service = env.start();
    let info = service.get("/info").await;
    assert_eq!(info["api"], honeypot_core::API_VERSION);
    assert_eq!(info["machine"]["os"], std::env::consts::OS);
    assert!(!info["machine"]["name"].as_str().unwrap().is_empty());
    let id = info["machine"]["id"].clone();
    assert!(!id.as_str().unwrap().is_empty());
    service.shutdown();

    let service = env.start();
    assert_eq!(service.get("/info").await["machine"]["id"], id);
    service.shutdown();

    // Another data folder is another machine for the app.
    let other = Env::no_repo();
    let service = other.start();
    assert_ne!(service.get("/info").await["machine"]["id"], id);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unknown_harness_has_no_models() {
    let env = Env::no_repo();
    let service = env.start();
    let (status, body) = service
        .call(reqwest::Method::GET, "/harnesses/nobody/models", None)
        .await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(body["error"]["code"], "unknown_harness", "{body}");
    service.shutdown();
}
