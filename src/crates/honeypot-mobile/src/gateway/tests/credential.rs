//! Both halves of the credential, everywhere, and what a phone loses with it.

use super::*;

const KEY: header::HeaderName = header::HeaderName::from_static("x-hp-key");

fn halves(pass: &str) -> (&str, &str) {
    pass.split_once('|').expect("two halves")
}

#[tokio::test]
async fn one_half_opens_nothing_on_any_route() {
    let site = Site::new();
    let (mine, other) = (site.phone("Mine").await, site.phone("Other").await);
    let ((cookie, key), (_, other_key)) = (halves(&mine), halves(&other));
    let crossed = format!("{cookie}|{other_key}");
    let no_cookie = format!("|{key}");
    let not_paired = refused(401, "not_paired");
    for pass in [cookie, &no_cookie, &crossed, "hp=|"] {
        for path in READS {
            assert_eq!(site.read(path, pass).await.refusal(), not_paired, "{path}");
        }
        for path in WRITES {
            let refusal = site.write(path, pass, json!({})).await.refusal();
            assert_eq!(refusal, not_paired, "{path}");
        }
    }
    let mut twice = get(LAN, "/api/board", &mine);
    let same = key.parse().expect("value");
    twice.headers_mut().append(KEY, same);
    assert_eq!(send(&site.lan, twice).await.refusal(), not_paired);
    let board = site.read("/api/board", &mine).await;
    assert_eq!(board.status, StatusCode::OK);
}

#[tokio::test]
async fn a_live_connection_needs_the_key_among_its_protocols() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let (cookie, key) = halves(&pass);
    // The key as a header is not what a page can send there.
    let origin = format!("http://{LAN}");
    let ask = |protocols: &str| {
        let request = get(LAN, "/api/events", &pass);
        let request = with(request, header::ORIGIN, &origin);
        with(request, header::SEC_WEBSOCKET_PROTOCOL, protocols)
    };
    let not_paired = refused(401, "not_paired");
    for protocols in ["hp", "hp, key.wrong", &format!("key.{key}")] {
        let refusal = send(&site.lan, ask(protocols)).await.refusal();
        assert_eq!(refusal, not_paired, "{protocols}");
    }
    // Past the credential: what is missing now is the rest of the handshake.
    let both = send(&site.lan, ask(&format!("hp, key.{key}"))).await;
    assert_eq!(both.refusal(), refused(400, "bad_request"));
    let no_cookie = without(ask(&format!("hp, key.{key}")), header::COOKIE);
    assert_eq!(send(&site.lan, no_cookie).await.refusal(), not_paired);
    assert!(!cookie.contains(key));
}

#[tokio::test]
async fn a_browser_that_pairs_again_replaces_itself_even_without_its_key() {
    let site = Site::new();
    let first = site.phone("Phone").await;
    let (cookie, _) = halves(&first);
    let body = json!({ "code": site.code(MobileChannel::Lan), "name": "Again" });
    let again = site.write("/api/pair", cookie, body).await;
    assert_eq!(again.status, StatusCode::OK);
    let names: Vec<_> = (site.gateway.devices().into_iter())
        .map(|device| device.name)
        .collect();
    assert_eq!(names, ["Again"]);
    // A wrong code takes nobody out.
    let again = again.pass();
    let (cookie, _) = halves(&again);
    site.code(MobileChannel::Lan);
    let body = json!({ "code": "x", "name": "P" });
    let wrong = site.write("/api/pair", cookie, body).await;
    assert_eq!(wrong.refusal(), refused(403, "bad_code"));
    assert_eq!(site.read("/api/board", &again).await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_revocation_that_cannot_be_written_is_told_and_kept_for_later() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("phones.json");
    let site = Site::with(Devices::load(path.clone()));
    let pass = site.phone("Lost").await;
    let id = site.gateway.devices()[0].id.clone();
    // A folder in the place of the file: nothing can be written there.
    std::fs::remove_file(&path).expect("removed");
    std::fs::create_dir(&path).expect("folder");
    std::fs::write(path.join("x"), "x").expect("full");

    assert!(site.gateway.revoke(&id).is_err());
    let refusal = site.read("/api/board", &pass).await.refusal();
    assert_eq!(refusal, refused(401, "not_paired"), "out at once");
    assert_eq!(site.gateway.devices().len(), 1, "and still to forget");
    let lines = || site.written.0.lock().expect("lines").clone();
    assert_eq!(lines(), ["paired Lost"]);

    std::fs::remove_dir_all(&path).expect("removed");
    site.gateway.settle().expect("written");
    assert!(site.gateway.devices().is_empty());
    assert_eq!(lines(), ["paired Lost", "revoked Lost"]);
    site.gateway.settle().expect("nothing left");
    assert_eq!(lines().len(), 2);
}
