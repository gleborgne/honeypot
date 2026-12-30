//! The visit mark: what is new since the human was last there.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use crate::common::*;
use futures_util::StreamExt;
use honeypot_service::Clock;
use jiff::Timestamp;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

/// 2027-01-15T08:00:00Z.
const START: i64 = 1_800_000_000;

fn at(minutes: i64) -> Value {
    json!(Timestamp::from_second(START + minutes * 60).unwrap())
}

async fn send(service: &Running, method: Method, path: &str, body: Option<Value>) -> Value {
    let (status, answer) = service.call(method, path, body).await;
    assert!(status.is_success(), "{path}: {status} {answer}");
    answer
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_mark_of_the_human() {
    let env = Env::no_repo();
    let minutes = Arc::new(AtomicI64::new(0));
    let start = || {
        let mut config = env.config();
        let minutes = Arc::clone(&minutes);
        config.clock = Clock::new(move || {
            Timestamp::from_second(START + minutes.load(Ordering::SeqCst) * 60).unwrap()
        });
        Running::start(config)
    };
    let clock = |now: i64| minutes.store(now, Ordering::SeqCst);

    // First start: nothing is new.
    let service = start();
    let visit = service.get("/visit").await;
    assert_eq!(
        visit,
        json!({ "mark": at(0), "present_at": at(0), "opened": {}, "read": {}, "summaries": {} })
    );

    // In view: the mark stays. Back after more than 30 minutes: it is the last time they were
    // there.
    clock(10);
    let present = |service| send(service, Method::POST, "/visit/present", None);
    let visit = present(&service).await;
    assert_eq!((&visit["mark"], &visit["present_at"]), (&at(0), &at(10)));
    clock(50);
    let visit = present(&service).await;
    assert_eq!((&visit["mark"], &visit["present_at"]), (&at(10), &at(50)));

    // Everything is seen, then not any more.
    let url = format!(
        "ws://{}/api/v1/events?token={}",
        service.addr, service.token
    );
    let (mut socket, _) = connect_async(url).await.unwrap();
    let seen = send(&service, Method::POST, "/visit/seen", None).await;
    assert_eq!((&seen["mark"], &seen["old_mark"]), (&at(50), &at(10)));
    tokio::time::timeout(TIMEOUT, async {
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            if frame["type"] == "visit_changed" {
                assert_eq!(frame["mark"], at(50));
                return;
            }
        }
        panic!("the stream closed early");
    })
    .await
    .unwrap();
    let undo = json!({ "mark": seen["old_mark"] });
    let visit = send(&service, Method::PUT, "/visit", Some(undo)).await;
    assert_eq!(visit["mark"], at(10));
    let ahead = json!({ "mark": at(500) });
    let visit = send(&service, Method::PUT, "/visit", Some(ahead)).await;
    assert_eq!(visit["mark"], at(50));

    // The tasks they opened, as long as these exist.
    let (kept, gone) = (service.new_task("A").await, service.new_task("B").await);
    for task in [&kept, &gone] {
        send(
            &service,
            Method::POST,
            &format!("/tasks/{task}/opened"),
            None,
        )
        .await;
    }
    let (status, error) = service.call(Method::POST, "/tasks/nope/opened", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error["error"]["code"], "unknown_task");
    let opened = service.get("/visit").await["opened"].clone();
    assert_eq!(opened[&kept], at(50));
    assert_eq!(opened[&gone], at(50));
    send(&service, Method::DELETE, &format!("/tasks/{gone}"), None).await;
    let opened = service.get("/visit").await["opened"].clone();
    assert_eq!(opened, json!({ kept.as_str(): at(50) }));
    service.shutdown();

    // Kept over a restart; a broken file is a first start.
    clock(60);
    let service = start();
    let visit = service.get("/visit").await;
    assert_eq!((&visit["mark"], &visit["opened"]), (&at(50), &opened));
    service.shutdown();
    std::fs::write(env.layout.visit_file(), "{ broken").unwrap();
    let service = start();
    let visit = service.get("/visit").await;
    assert_eq!(
        visit,
        json!({ "mark": at(60), "present_at": at(60), "opened": {}, "read": {}, "summaries": {} })
    );
    service.shutdown();
}
