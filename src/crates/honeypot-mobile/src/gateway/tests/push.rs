//! The notifications of a phone, asked for, sent and stopped.

use std::sync::{Arc, Mutex};

use super::*;
use crate::push::PushPost;
use crate::push_watch::{news, tell};

const APPLE: &str = "https://web.push.apple.com/QGxhYmM";

/// Keeps the addresses called, and answers `status`.
struct Kept {
    called: Mutex<Vec<String>>,
    status: u16,
}

impl PushPost for Kept {
    fn post(&self, endpoint: &str, authorization: &str) -> Result<u16, String> {
        assert!(authorization.starts_with("vapid t="));
        self.called.lock().expect("lock").push(endpoint.to_owned());
        Ok(self.status)
    }
}

async fn away(site: &Site) -> String {
    let body = json!({ "code": site.code(MobileChannel::Tailscale), "name": "Away" });
    let paired = send(&site.tailnet, post(TAILNET, "/api/pair", "", &body)).await;
    assert_eq!(paired.status, StatusCode::OK);
    paired.pass()
}

async fn ask(site: &Site, pass: &str, path: &str, body: Value) -> Reply {
    send(&site.tailnet, post(TAILNET, path, pass, &body)).await
}

async fn is_on(site: &Site, pass: &str) -> bool {
    let reply = send(&site.tailnet, get(TAILNET, "/api/push", pass)).await;
    reply.json()["on"] == json!(true)
}

/// A phone that asked to be told.
async fn told(site: &Site) -> String {
    let pass = away(site).await;
    let key = ask(site, &pass, "/api/push/key", json!({})).await.json();
    assert!(key["key"].as_str().is_some_and(|key| key.len() == 87));
    let again = ask(site, &pass, "/api/push/key", json!({})).await.json();
    assert_eq!(key, again, "a phone keeps its key");
    assert!(!is_on(site, &pass).await);
    let on = ask(site, &pass, "/api/push/on", json!({ "endpoint": APPLE })).await;
    assert_eq!(on.status, StatusCode::NO_CONTENT, "{}", on.json());
    assert!(is_on(site, &pass).await);
    pass
}

#[tokio::test]
async fn a_phone_is_told_once_of_what_is_new_and_never_while_it_looks() {
    let site = Site::new();
    let _pass = told(&site).await;
    let inner = &site.gateway.0;
    assert!(news(inner).is_empty(), "what waited already is no news");
    let device = site.gateway.devices()[0].id.clone();
    inner.push.forget_what_waits();
    let looks = inner.push.listens(&device);
    assert!(news(inner).is_empty(), "the page is open");
    drop(looks);
    inner.push.forget_what_waits();
    let phones = news(inner);
    assert_eq!(phones.len(), 1);
    assert_eq!(phones[0].endpoint, APPLE);
    assert!(news(inner).is_empty(), "said once");
}

#[tokio::test]
async fn a_phone_that_left_is_no_longer_called() {
    let site = Site::new();
    let pass = told(&site).await;
    let inner = &site.gateway.0;
    for (status, on) in [(201, true), (500, true), (410, false)] {
        let kept = Kept {
            called: Mutex::default(),
            status,
        };
        tell(&Arc::downgrade(inner), &kept, inner.devices.push_targets());
        assert_eq!(*kept.called.lock().expect("lock"), [APPLE]);
        assert_eq!(is_on(&site, &pass).await, on, "{status}");
    }
}

#[tokio::test]
async fn a_phone_stops_its_notifications_and_a_removed_one_has_none() {
    let site = Site::new();
    let pass = told(&site).await;
    ask(&site, &pass, "/api/push/off", json!({})).await;
    assert!(!is_on(&site, &pass).await);
    let late = ask(&site, &pass, "/api/push/on", json!({ "endpoint": APPLE })).await;
    assert_eq!(late.refusal(), refused(409, "state_changed"));
    told(&site).await;
    let inner = &site.gateway.0;
    let device = inner.devices.push_targets()[0].device.clone();
    assert!(site.gateway.revoke(&device).expect("revoked"));
    assert!(inner.devices.push_targets().is_empty());
}

#[tokio::test]
async fn the_pc_calls_no_address_but_those_of_push_services_and_only_over_https() {
    let site = Site::new();
    let lan = site.phone("Lan").await;
    for path in ["/api/push/key", "/api/push/on"] {
        let reply = site.write(path, &lan, json!({ "endpoint": APPLE })).await;
        assert_eq!(reply.refusal(), refused(409, "not_encrypted"));
    }
    let pass = away(&site).await;
    ask(&site, &pass, "/api/push/key", json!({})).await;
    let inside = json!({ "endpoint": "https://192.168.1.1/admin" });
    let reply = ask(&site, &pass, "/api/push/on", inside).await;
    assert_eq!(reply.refusal(), refused(400, "push_unknown"));
}

#[test]
fn the_notifications_of_a_phone_survive_a_restart() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("phones.json");
    let devices = Devices::load(path.clone());
    let now = jiff::Timestamp::now();
    let added = devices.add("Away", MobileChannel::Tailscale, now);
    let id = added.expect("added").0.id;
    let key = devices.push_key(&id).expect("key").expect("a phone");
    assert!(devices.start_push(&id, APPLE).expect("written"));
    let again = Devices::load(path).push_targets();
    assert_eq!((&again[0].key, again[0].endpoint.as_str()), (&key, APPLE));
}
