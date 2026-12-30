//! The live event stream: `GET /api/v1/events` (WebSocket), with reconnection and backoff.
//!
//! Every durable change (journal line, project event, catalog reload...) becomes a
//! [`ServiceEvent::Changed`]: the cache refetches what the screens show. The ephemeral `delta`
//! frames (text being typed) are not shown yet.
//!
//! Catch-up: the stream is opened without filters, so it carries the `chat_event` frames of every
//! free chat. Nothing is replayed after a reconnection; instead each connection starts with a
//! `Changed`, and a `Changed` invalidates the cache, so the open chat is read again whole
//! (`GET /chats/{c}` returns the full transcript): no frame can be missed. Execution journals
//! are read incrementally with `?from=` (see `HttpClient::read_journal`).
//!
//! A cut can be silent: a computer that sleeps, a tunnel that hangs. The client pings, and
//! gives up a connection that says nothing for too long ([`Heartbeat`]).

use std::sync::mpsc::Sender;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone)]
pub(crate) struct Peer {
    pub id: String,
    pub door: Arc<AtomicBool>,
    pub verified: Arc<AtomicBool>,
}
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use super::{ClientError, ServiceEvent};

/// Exponential backoff between reconnection attempts, reset after a successful connection.
#[derive(Debug, Clone)]
pub struct Backoff {
    initial: Duration,
    max: Duration,
    next: Duration,
}

impl Backoff {
    pub fn new(initial: Duration, max: Duration) -> Self {
        Self {
            initial,
            max,
            next: initial,
        }
    }

    /// Delay before the next attempt; doubles each time, up to `max`.
    pub fn next_delay(&mut self) -> Duration {
        let delay = self.next;
        self.next = (self.next * 2).min(self.max);
        delay
    }

    pub fn reset(&mut self) {
        self.next = self.initial;
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new(Duration::from_millis(500), Duration::from_secs(10))
    }
}

/// How a dead connection is noticed.
#[derive(Debug, Clone, Copy)]
pub struct Heartbeat {
    /// Quiet time before each ping.
    pub every: Duration,
    /// Longest silence (no frame, no answer to a ping) before the connection counts as lost.
    pub silence: Duration,
}

impl Default for Heartbeat {
    fn default() -> Self {
        Self {
            every: Duration::from_secs(10),
            silence: Duration::from_secs(25),
        }
    }
}

/// The event a text frame turns into, if any.
pub fn frame_event(text: &str) -> Option<ServiceEvent> {
    let frame: Value = serde_json::from_str(text).ok()?;
    match frame.get("type").and_then(Value::as_str)? {
        // Greeting, and streamed text that is not journaled.
        "hello" | "delta" => None,
        "changed" => Some(
            frame
                .get("task")
                .and_then(Value::as_str)
                .map_or(ServiceEvent::Changed, |id| {
                    ServiceEvent::TaskChanged(id.into())
                }),
        ),
        // journal, project_event, global_event, catalog_reloaded, notification, task_proposed,
        // permission_learned, and `lagged` (frames were dropped: refetch everything).
        _ => Some(ServiceEvent::Changed),
    }
}

/// `http://127.0.0.1:7420` -> `ws://127.0.0.1:7420/api/v1/events`.
pub fn events_url(base_url: &str) -> String {
    let base = base_url.trim_end_matches('/');
    let base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        format!("ws://{base}")
    };
    format!("{base}/api/v1/events")
}

fn ws_error(error: &WsError, base_url: &str) -> ClientError {
    match error {
        WsError::Http(response) if response.status().as_u16() == 401 => ClientError::Unauthorized,
        WsError::Io(_) | WsError::ConnectionClosed | WsError::AlreadyClosed => {
            ClientError::Unavailable(base_url.to_owned())
        }
        other => ClientError::BadResponse(other.to_string()),
    }
}

/// Follows the event stream until `events` is dropped. Sends [`ServiceEvent::Connected`] (and a
/// `Changed`, to catch up) at each connection, [`ServiceEvent::Disconnected`] when it drops.
/// `token` is read at each attempt (the token file may appear after the service starts).
pub async fn follow(
    base_url: String,
    token: impl Fn() -> String,
    events: Sender<ServiceEvent>,
    backoff: Backoff,
    heartbeat: Heartbeat,
) {
    follow_peer(base_url, token, events, backoff, heartbeat, None).await;
}

pub(crate) async fn follow_peer(
    base_url: String,
    token: impl Fn() -> String,
    events: Sender<ServiceEvent>,
    mut backoff: Backoff,
    heartbeat: Heartbeat,
    peer: Option<Peer>,
) {
    let allowed = || peer.as_ref().is_none_or(|p| p.door.load(Ordering::SeqCst));
    let url = format!("{}?compact=true", events_url(&base_url));
    loop {
        if !allowed() {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        let reason = match connect(&url, &token(), peer.as_ref()).await {
            Ok(mut socket) => {
                if !allowed() {
                    if let Some(p) = &peer {
                        p.verified.store(false, Ordering::SeqCst);
                    }
                    continue;
                }
                backoff.reset();
                if events.send(ServiceEvent::Connected).is_err()
                    || events.send(ServiceEvent::Changed).is_err()
                {
                    return;
                }
                let mut heard = Instant::now();
                loop {
                    if !allowed() {
                        break ClientError::Unavailable(base_url.clone());
                    }
                    let received = tokio::select! {
                        received = socket.next() => received,
                        () = tokio::time::sleep(heartbeat.every) => {
                            if heard.elapsed() >= heartbeat.silence {
                                break ClientError::Unavailable(base_url.clone());
                            }
                            let ping = socket.send(Message::Ping(Default::default()));
                            match tokio::time::timeout(heartbeat.silence, ping).await {
                                Ok(Ok(())) => continue,
                                Ok(Err(error)) => break ws_error(&error, &base_url),
                                Err(_) => break ClientError::Unavailable(base_url.clone()),
                            }
                        }
                    };
                    if !allowed() {
                        break ClientError::Unavailable(base_url.clone());
                    }
                    heard = Instant::now();
                    match received {
                        Some(Ok(Message::Text(text))) => {
                            if let Some(event) = frame_event(text.as_str())
                                && events.send(event).is_err()
                            {
                                return;
                            }
                        }
                        Some(Ok(Message::Close(_))) | None => {
                            break ClientError::Unavailable(base_url.clone());
                        }
                        Some(Err(error)) => break ws_error(&error, &base_url),
                        Some(Ok(_)) => {}
                    }
                }
            }
            Err(error) => ws_error(&error, &base_url),
        };
        if let Some(p) = &peer {
            p.verified.store(false, Ordering::SeqCst);
        }
        if events
            .send(ServiceEvent::Disconnected(reason.to_string()))
            .is_err()
        {
            return;
        }
        tokio::time::sleep(backoff.next_delay()).await;
    }
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(url: &str, token: &str, peer: Option<&Peer>) -> Result<Socket, WsError> {
    let mut request = url.into_client_request()?;
    if let Ok(value) = HeaderValue::from_str(&format!("Bearer {token}")) {
        request.headers_mut().insert("Authorization", value);
    }
    if let Some(peer) = peer {
        let id = HeaderValue::from_str(&peer.id)
            .map_err(|e| WsError::Io(std::io::Error::new(std::io::ErrorKind::InvalidInput, e)))?;
        request.headers_mut().insert("x-honeypot-machine", id);
    }
    let connecting = connect_async(request);
    match tokio::time::timeout(Duration::from_secs(5), connecting).await {
        Ok(result) => result.map(|(socket, response)| {
            if let Some(peer) = peer {
                let verified = response
                    .headers()
                    .get("x-honeypot-machine")
                    .is_some_and(|id| id.as_bytes() == peer.id.as_bytes());
                peer.verified.store(verified, Ordering::SeqCst);
            }
            socket
        }),
        Err(_) => Err(WsError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "connection timed out",
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_up_to_the_max_and_resets() {
        let mut backoff = Backoff::new(Duration::from_millis(500), Duration::from_secs(3));
        let delays: Vec<u64> = (0..5)
            .map(|_| backoff.next_delay().as_millis() as u64)
            .collect();
        assert_eq!(delays, [500, 1000, 2000, 3000, 3000]);
        backoff.reset();
        assert_eq!(backoff.next_delay(), Duration::from_millis(500));
    }

    #[test]
    fn durable_frames_mean_changed_and_the_others_are_ignored() {
        let journal = r#"{"type":"journal","execution":"e1","envelope":{"v":1,"seq":2,"ts":"2026-12-01T10:00:00Z","event":{"type":"status_changed","status":"running"}}}"#;
        assert_eq!(frame_event(journal), Some(ServiceEvent::Changed));
        assert_eq!(
            frame_event(r#"{"type":"project_event","project":"demo","envelope":{}}"#),
            Some(ServiceEvent::Changed)
        );
        // A line of a free chat's journal: the chat on screen is read again.
        let chat = r#"{"type":"chat_event","project":"demo","chat":"c1","envelope":{"v":1,"seq":4,"ts":"2026-12-01T10:00:00Z","event":{"type":"agent_message","step":"chat","agent":"chat","text":"hi"}}}"#;
        assert_eq!(frame_event(chat), Some(ServiceEvent::Changed));
        assert_eq!(
            frame_event(r#"{"type":"lagged","skipped":3}"#),
            Some(ServiceEvent::Changed)
        );
        assert_eq!(
            frame_event(r#"{"type":"stall_alerts_changed","alerts":["a1"],"overdue":[]}"#),
            Some(ServiceEvent::Changed)
        );
        // The concierge published a digest or changed state: its panel is read again.
        assert_eq!(
            frame_event(r#"{"type":"concierge_changed"}"#),
            Some(ServiceEvent::Changed)
        );
        assert_eq!(frame_event(r#"{"type":"hello","version":"0.1.0"}"#), None);
        assert_eq!(
            frame_event(r#"{"type":"delta","execution":"e1","step":"s","agent":"a","text":"x"}"#),
            None
        );
        assert_eq!(frame_event("not json"), None);
    }

    #[test]
    fn events_url_follows_the_scheme() {
        assert_eq!(
            events_url("http://127.0.0.1:7420/"),
            "ws://127.0.0.1:7420/api/v1/events"
        );
        assert_eq!(
            events_url("127.0.0.1:9000"),
            "ws://127.0.0.1:9000/api/v1/events"
        );
    }

    /// Nothing listens on the port: each attempt reports a disconnection, spaced by the backoff.
    #[test]
    fn reconnects_with_backoff_while_the_service_is_down() {
        let port = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let backoff = Backoff::new(Duration::from_millis(10), Duration::from_millis(20));
        runtime.spawn(follow(
            format!("http://127.0.0.1:{port}"),
            String::new,
            tx,
            backoff,
            Heartbeat::default(),
        ));
        let mut disconnections = 0;
        // A refused connection can take a couple of seconds on Windows.
        while let Ok(event) = rx.recv_timeout(Duration::from_secs(15)) {
            assert!(matches!(event, ServiceEvent::Disconnected(_)), "{event:?}");
            disconnections += 1;
            if disconnections == 2 {
                break;
            }
        }
        assert_eq!(disconnections, 2);
        drop(rx);
        runtime.shutdown_background();
    }

    /// A server that accepts the stream, answers the pings or not, and never sends anything.
    async fn quiet_server(answers: bool) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                    if answers {
                        while let Some(Ok(_)) = socket.next().await {}
                    } else {
                        std::future::pending::<()>().await;
                    }
                });
            }
        });
        url
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_silent_connection_is_given_up_and_a_quiet_one_is_kept() {
        let heartbeat = Heartbeat {
            every: Duration::from_millis(30),
            silence: Duration::from_millis(180),
        };
        let check = |answers: bool| async move {
            let (tx, rx) = std::sync::mpsc::channel();
            let url = quiet_server(answers).await;
            let following =
                tokio::spawn(follow(url, String::new, tx, Backoff::default(), heartbeat));
            tokio::time::sleep(Duration::from_millis(450)).await;
            let lost = rx
                .try_iter()
                .any(|e| matches!(e, ServiceEvent::Disconnected(_)));
            assert_eq!(lost, !answers, "answers to pings: {answers}");
            following.abort();
        };
        tokio::join!(check(false), check(true));
    }
}
