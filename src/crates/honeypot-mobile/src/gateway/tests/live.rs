//! What travels to a phone that looks at a screen: only what changed since the version it holds,
//! squeezed, one change at a time, and nothing once it is revoked.

use flate2::read::GzDecoder;
use futures_util::{SinkExt, StreamExt};
use honeypot_api::patch;
use honeypot_client::ServiceClient as _;
use std::io::Read as _;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use super::*;
use crate::answers::PATCH;

const CHAT: &str = "/api/chats/chat-quotas?lang=en";

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A site that listens for real.
struct Open {
    site: Site,
    listening: Listening,
    address: std::net::SocketAddr,
    origin: String,
    pass: String,
}

impl Open {
    async fn new() -> Self {
        let site = Site::new();
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let address = listener.local_addr().expect("address");
        let door = Door::lan(address);
        let origin = door.url().to_owned();
        let listening = site.gateway.listen(listener, door).expect("listening");
        let pass = site.phone("Phone").await;
        Self {
            site,
            listening,
            address,
            origin,
            pass,
        }
    }

    async fn connect(&self, origin: &str, pass: &str) -> Option<Socket> {
        let (cookie, key) = pass.split_once('|').expect("two halves");
        let protocols = format!("hp, key.{key}");
        let mut request = format!("ws://{}/api/events", self.address)
            .into_client_request()
            .expect("request");
        let headers = request.headers_mut();
        headers.insert(header::ORIGIN, origin.parse().expect("origin"));
        headers.insert(header::COOKIE, cookie.parse().expect("cookie"));
        let protocols = protocols.parse().expect("protocols");
        headers.insert(header::SEC_WEBSOCKET_PROTOCOL, protocols);
        let (mut socket, answer) = tokio_tungstenite::connect_async(request).await.ok()?;
        assert_eq!(answer.headers()[header::SEC_WEBSOCKET_PROTOCOL], "hp");
        assert_eq!(said(&mut socket).await["type"], "ping");
        Some(socket)
    }

    async fn phone(&self) -> Socket {
        let connected = self.connect(&self.origin, &self.pass).await;
        connected.expect("connected")
    }

    /// The view as it is now, and its tag.
    async fn view(&self, path: &str) -> (Value, String) {
        let reply = self.site.read(path, &self.pass).await;
        (reply.json(), tag(&reply))
    }

    async fn write(&self, text: &str) {
        let body = json!({ "key": text.replace(' ', "-"), "text": text });
        let path = "/api/chats/chat-quotas/messages";
        let sent = self.site.write(path, &self.pass, body).await;
        assert!(sent.status.is_success(), "{}", sent.json());
    }
}

fn tag(reply: &Reply) -> String {
    reply.headers[header::ETAG]
        .to_str()
        .expect("a tag")
        .to_owned()
}

/// The next message, or null when nothing comes.
async fn said(socket: &mut Socket) -> Value {
    let next = tokio::time::timeout(Duration::from_secs(3), socket.next()).await;
    let Ok(Some(Ok(message))) = next else {
        return Value::Null;
    };
    serde_json::from_str(message.to_text().expect("text")).unwrap_or_default()
}

/// The next message about a view.
async fn told(socket: &mut Socket) -> Value {
    loop {
        let message = said(socket).await;
        if message.is_null() || message["path"].is_string() {
            return message;
        }
    }
}

async fn tell(socket: &mut Socket, message: Value) {
    let message = Message::text(message.to_string());
    socket.send(message).await.expect("sent");
}

#[tokio::test]
async fn a_screen_is_sent_what_changes_in_it_one_change_at_a_time() {
    let open = Open::new().await;
    let (held, tag) = open.view(CHAT).await;
    let mut socket = open.phone().await;
    let named = json!({ "watch": null, "views": [{ "path": CHAT, "tag": tag }] });
    tell(&mut socket, named).await;

    open.write("first words").await;
    let first = told(&mut socket).await;
    assert_eq!(first["type"], "view", "{first}");
    assert_eq!(
        (&first["path"], &first["base"]),
        (&json!(CHAT), &json!(tag))
    );
    let held = patch::apply(&held, &first["patch"]).expect("made for what is held");
    assert!(held.to_string().contains("first words"));

    // It does not say that it has it: the rest waits, and comes at once as one change.
    open.write("second words").await;
    open.write("third words").await;
    assert!(told(&mut socket).await.is_null(), "one change at a time");
    let got = json!({ "got": { "path": CHAT, "tag": first["tag"] } });
    tell(&mut socket, got).await;
    let rest = told(&mut socket).await;
    assert_eq!(rest["base"], first["tag"], "{rest}");
    let held = patch::apply(&held, &rest["patch"]).expect("made for what is held");
    let held = held.to_string();
    assert!(held.contains("second words") && held.contains("third words"));
    assert!(rest.to_string().len() < held.len() / 2);
    open.listening.stop().await;
}

#[tokio::test]
async fn a_view_older_than_what_the_pc_remembers_is_read_again() {
    let open = Open::new().await;
    let mut socket = open.phone().await;
    let views = json!([
        { "path": CHAT, "tag": "\"of another day\"" },
        { "path": "/api/new-task", "tag": "\"not followed\"" },
    ]);
    tell(&mut socket, json!({ "watch": null, "views": views })).await;
    let stale = told(&mut socket).await;
    assert_eq!(stale, json!({ "type": "stale", "path": CHAT }));
    // It was read meanwhile: nothing more to say.
    let (_, tag) = open.view(CHAT).await;
    let named = json!({ "watch": null, "views": [{ "path": CHAT, "tag": tag }] });
    tell(&mut socket, named).await;
    assert!(told(&mut socket).await.is_null());
    open.listening.stop().await;
}

#[tokio::test]
async fn a_revoked_phone_loses_its_live_connection_at_once() {
    let open = Open::new().await;
    assert!(
        open.connect("http://evil.example", &open.pass)
            .await
            .is_none()
    );
    assert!(open.connect(&open.origin, "hp=no|no").await.is_none());

    let (_, tag) = open.view(CHAT).await;
    let mut socket = open.phone().await;
    // What a phone says there and means nothing changes nothing.
    tell(&mut socket, json!({})).await;
    let named = json!({ "watch": null, "views": [{ "path": CHAT, "tag": tag }] });
    tell(&mut socket, named).await;
    let id = open.site.gateway.devices()[0].id.clone();
    open.site.gateway.revoke(&id).expect("written");
    let chat = "chat-quotas".into();
    let words = honeypot_client::OutgoingMessage {
        id: None,
        text: "not for this phone".into(),
        images: Vec::new(),
        hold: false,
    };
    let _ = open.site.client.send_chat(&chat, words);
    let said = tokio::time::timeout(Duration::from_secs(5), async {
        let mut said = Vec::new();
        while let Some(Ok(message)) = socket.next().await {
            said.push(message.to_string());
        }
        said
    });
    let said = said.await.expect("closed at once").concat();
    assert!(said.contains("revoked"), "{said}");
    assert!(!said.contains("not for this phone"), "{said}");

    open.listening.stop().await;
    let free = TcpListener::bind(open.address).await;
    assert!(free.is_ok(), "the port is free");
}

#[tokio::test]
async fn a_read_gives_what_changed_since_the_version_the_phone_names() {
    let site = Site::new();
    let pass = site.phone("Reader").await;
    let first = site.read(CHAT, &pass).await;
    let ask = |pass: &str, patches: bool| {
        let request = with(get(LAN, CHAT, pass), header::IF_NONE_MATCH, &tag(&first));
        match patches {
            true => with(request, PATCH, "1"),
            false => request,
        }
    };
    let same = send(&site.lan, ask(&pass, true)).await;
    assert_eq!(same.status, StatusCode::NOT_MODIFIED);
    assert!(same.body.is_empty());
    let stranger = send(&site.lan, ask("", true)).await;
    assert_eq!(stranger.status, StatusCode::UNAUTHORIZED);

    let body = json!({ "key": "k1", "text": "a few words" });
    let path = "/api/chats/chat-quotas/messages";
    assert!(site.write(path, &pass, body).await.status.is_success());
    // An older page does not know the changes: it gets everything.
    let whole = send(&site.lan, ask(&pass, false)).await;
    assert!(!whole.headers.contains_key(PATCH));
    let change = send(&site.lan, ask(&pass, true)).await;
    assert_eq!(change.headers[PATCH].to_str().ok(), Some(&*tag(&first)));
    assert_eq!(tag(&change), tag(&whole));
    let now = patch::apply(&first.json(), &change.json()).expect("made for it");
    assert_eq!(now, whole.json());
    assert!(change.body.len() < whole.body.len());
}

#[tokio::test]
async fn a_file_the_browser_already_has_is_not_sent_again() {
    let site = Site::new();
    let first = site.read("/theme.css", "").await;
    let again = with(
        get(LAN, "/theme.css", ""),
        header::IF_NONE_MATCH,
        &tag(&first),
    );
    let again = send(&site.lan, again).await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert!(again.body.is_empty() && !first.body.is_empty());
    let other = with(get(LAN, "/theme.css", ""), header::IF_NONE_MATCH, "W/\"x\"");
    assert_eq!(send(&site.lan, other).await.status, StatusCode::OK);
}

#[tokio::test]
async fn what_is_long_is_squeezed_for_a_phone_that_can_read_it() {
    let site = Site::new();
    let pass = site.phone("Reader").await;
    for path in ["/api/board", "/api/strings?lang=fr"] {
        let plain = site.read(path, &pass).await;
        assert!(!plain.headers.contains_key(header::CONTENT_ENCODING));
        let request = with(get(LAN, path, &pass), header::ACCEPT_ENCODING, "gzip, br");
        let squeezed = send(&site.lan, request).await;
        assert_eq!(squeezed.headers[header::CONTENT_ENCODING], "gzip", "{path}");
        assert!(squeezed.body.len() * 2 < plain.body.len(), "{path}");
        let mut text = Vec::new();
        let mut reader = GzDecoder::new(&squeezed.body[..]);
        reader.read_to_end(&mut text).expect("gzip");
        assert_eq!(text, plain.body, "{path}");
    }
}
