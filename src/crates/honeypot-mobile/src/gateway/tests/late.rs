//! What was let in, and comes too late: a phone revoked meanwhile, a door that closes.

use std::convert::Infallible;

use axum::body::Bytes;
use futures_util::stream;
use tokio::sync::oneshot;

use super::*;

const SOON: Duration = Duration::from_secs(5);

/// Sends a message whose body only comes once `meanwhile` is done.
async fn slow_message(site: &Site, pass: &str, meanwhile: impl FnOnce()) -> Reply {
    let (let_in, was_let_in) = oneshot::channel();
    let (go, wait) = oneshot::channel::<()>();
    let text = json!({ "key": "k", "text": "too late", "images": [] }).to_string();
    let body = stream::once(async move {
        // Read only past the check of the phone.
        let _ = let_in.send(());
        let _ = wait.await;
        Ok::<_, Infallible>(Bytes::from(text))
    });
    let mut request = post(LAN, "/api/tasks/t-vague/messages", pass, &Value::Null);
    *request.body_mut() = Body::from_stream(body);
    let door = site.lan.clone();
    let reply = tokio::spawn(async move { send(&door, request).await });
    was_let_in.await.expect("let in");
    meanwhile();
    go.send(()).expect("waiting");
    reply.await.expect("an answer")
}

#[tokio::test]
async fn a_phone_revoked_while_it_writes_writes_nothing() {
    let site = Site::new();
    let (lost, kept) = (site.phone("Lost").await, site.phone("Kept").await);
    let devices = site.gateway.devices();
    let id = &devices.iter().find(|d| d.name == "Lost").expect("lost").id;
    let reply = slow_message(&site, &lost, || {
        assert!(site.gateway.revoke(id).expect("written"));
    });
    assert_eq!(reply.await.refusal(), refused(401, "not_paired"));
    let thread = site.read("/api/tasks/t-vague/thread", &kept).await;
    assert!(!thread.json().to_string().contains("too late"));
}

#[tokio::test]
async fn a_door_that_closes_starts_nothing() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let reply = slow_message(&site, &pass, || {
        site.stop.send(true).expect("open");
    });
    assert_eq!(reply.await.refusal(), refused(503, "service_down"));
}

#[tokio::test]
async fn a_closed_gateway_no_longer_holds_its_client() {
    let client: Arc<dyn RemoteClient> = Arc::new(MockClient::new());
    let held = Arc::downgrade(&client);
    let new = |client| {
        let log = Box::new(Written::default());
        Gateway::new(client, Devices::in_memory(), log, "test")
    };
    let gateway = new(client);
    let (asks, still_asked) = std::sync::mpsc::channel::<()>();
    let at_work = tokio::task::spawn_blocking({
        let client = gateway.0.client();
        move || {
            let _ = still_asked.recv();
            drop(client);
        }
    });
    let someone = gateway.clone();
    assert!(!gateway.close(Duration::from_millis(50)).await);
    drop(asks);
    at_work.await.expect("ended");
    assert!(someone.close(SOON).await);
    assert!(held.upgrade().is_none(), "the token of the service is gone");
}

#[tokio::test]
async fn a_key_used_for_something_else_is_refused() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let message = |text: &str| json!({ "key": "k", "text": text, "images": [] });
    let path = "/api/tasks/t-vague/messages";
    let first = site.write(path, &pass, message("first words")).await;
    assert_eq!(first.status, StatusCode::NO_CONTENT);
    let reused = refused(409, "key_reused");
    let other = site.write(path, &pass, message("other words")).await;
    assert_eq!(other.refusal(), reused);
    let elsewhere = site
        .write("/api/tasks/t-azure/messages", &pass, message("first words"))
        .await;
    assert_eq!(elsewhere.refusal(), reused);
    let thread = site.read("/api/tasks/t-vague/thread", &pass).await;
    let text = thread.json().to_string();
    assert!(text.contains("first words") && !text.contains("other words"));
}
