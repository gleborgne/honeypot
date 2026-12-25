//! The connections of one door. Anyone on the network can open one: each has little time to say
//! what it wants, and nobody can take every place.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::Router;
use hyper::Request;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::{Service, service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinSet;

/// What a connection may take.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// To send the head of a request.
    pub head: Duration,
    /// Of a connection. A live connection of a paired phone has no such end.
    pub life: Duration,
    /// For the last request, once the life is over.
    pub ending: Duration,
    pub places: usize,
    /// For one address of the network. This machine has no such limit: `tailscale serve` brings
    /// every phone from there.
    pub places_each: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            head: Duration::from_secs(10),
            life: Duration::from_secs(10 * 60),
            ending: Duration::from_secs(60),
            places: 128,
            places_each: 16,
        }
    }
}

/// Answers on `listener` until `closing`, then waits for the open requests. Dropped, it cuts them.
pub(crate) async fn serve(
    listener: TcpListener,
    app: Router,
    limits: Limits,
    mut closing: watch::Receiver<bool>,
) {
    let places = Places::default();
    let mut open = JoinSet::new();
    loop {
        let accepted = tokio::select! {
            () = closed(&mut closing) => break,
            Some(_) = open.join_next(), if !open.is_empty() => continue,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            // Without a place, the connection is dropped here.
            Ok((stream, peer)) => {
                if let Some(place) = places.take(peer.ip(), &limits) {
                    open.spawn(answer(stream, app.clone(), place, limits, closing.clone()));
                }
            }
            // Too many open files, for example: trying again at once would only burn the processor.
            Err(error) => {
                tracing::warn!(%error, "a phone could not connect");
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
    drop(listener);
    while open.join_next().await.is_some() {}
}

pub(crate) async fn closed(closing: &mut watch::Receiver<bool>) {
    let _ = closing.wait_for(|closing| *closing).await;
}

async fn answer(
    stream: TcpStream,
    app: Router,
    place: Arc<Place>,
    limits: Limits,
    mut closing: watch::Receiver<bool>,
) {
    let routes = TowerToHyperService::new(app);
    let service = service_fn(move |mut request: Request<Incoming>| {
        // A live connection outlives this function: its route keeps the place.
        request.extensions_mut().insert(place.clone());
        routes.call(request)
    });
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(limits.head)
        // One request each. A phone that sleeps between two requests writes the second one on a
        // connection nobody holds any more, and believes that the PC is away.
        .keep_alive(false)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades();
    let mut connection = std::pin::pin!(connection);
    tokio::select! {
        // An error here is a phone that left, or that was too slow.
        _ = connection.as_mut() => return,
        () = closed(&mut closing) => {}
        () = tokio::time::sleep(limits.life) => {}
    }
    connection.as_mut().graceful_shutdown();
    let _ = tokio::time::timeout(limits.ending, connection).await;
}

#[derive(Clone, Default)]
struct Places(Arc<Mutex<HashMap<IpAddr, usize>>>);

/// Given back when dropped.
pub(crate) struct Place {
    places: Places,
    address: IpAddr,
}

impl Places {
    fn taken(&self) -> MutexGuard<'_, HashMap<IpAddr, usize>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn take(&self, address: IpAddr, limits: &Limits) -> Option<Arc<Place>> {
        let address = address.to_canonical();
        let mut taken = self.taken();
        let all: usize = taken.values().sum();
        let here = taken.entry(address).or_default();
        let full = !address.is_loopback() && *here >= limits.places_each;
        if full || all >= limits.places {
            if *here == 0 {
                taken.remove(&address);
            }
            return None;
        }
        *here += 1;
        let places = self.clone();
        Some(Arc::new(Place { places, address }))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut taken = self.places.taken();
        if let Some(here) = taken.get_mut(&self.address) {
            *here -= 1;
            if *here == 0 {
                taken.remove(&self.address);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    use axum::body::Bytes;
    use axum::routing::{get, post};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::task::JoinHandle;

    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn one_address_cannot_take_every_place() {
        let limits = Limits {
            places: 6,
            places_each: 2,
            ..Limits::default()
        };
        let places = Places::default();
        let ip = |text: &str| text.parse::<IpAddr>().expect("address");
        let mut held = vec![
            places.take(ip("192.168.1.9"), &limits),
            places.take(ip("::ffff:192.168.1.9"), &limits),
        ];
        assert!(held.iter().all(Option::is_some));
        assert!(places.take(ip("192.168.1.9"), &limits).is_none());
        // Every phone of the tailnet comes from this machine.
        for _ in 0..4 {
            held.push(places.take(ip("127.0.0.1"), &limits));
        }
        assert!(held.iter().all(Option::is_some));
        for address in ["127.0.0.1", "192.168.1.10"] {
            assert!(places.take(ip(address), &limits).is_none(), "{address}");
        }
        held.clear();
        assert!(places.taken().is_empty());
    }

    async fn open(limits: Limits) -> (SocketAddr, watch::Sender<bool>, JoinHandle<()>) {
        let app = Router::new()
            .route("/", get(|| async { "here" }))
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    "at last"
                }),
            )
            .route("/body", post(|_: Bytes| async { "read" }));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let address = listener.local_addr().expect("address");
        let (stop, closing) = watch::channel(false);
        let task = tokio::spawn(serve(listener, app, limits, closing));
        (address, stop, task)
    }

    async fn said(address: SocketAddr, words: &str) -> TcpStream {
        let mut stream = TcpStream::connect(address).await.expect("connected");
        stream.write_all(words.as_bytes()).await.expect("sent");
        stream
    }

    /// What comes until the gateway hangs up. A reset is a way to hang up too.
    async fn rest(mut stream: TcpStream) -> String {
        let mut bytes = Vec::new();
        let read = tokio::time::timeout(SOON, stream.read_to_end(&mut bytes));
        let _ = read.await.expect("the gateway hangs up");
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[tokio::test]
    async fn a_silent_or_slow_connection_is_cut() {
        let limits = Limits {
            head: Duration::from_millis(200),
            ..Limits::default()
        };
        let (address, _stop, _task) = open(limits).await;
        for words in ["", "GET / HTTP/1.1\r\nHost: x\r\nX-Slow"] {
            assert!(!rest(said(address, words).await).await.contains("here"));
        }
    }

    #[tokio::test]
    async fn a_phone_is_told_not_to_use_its_connection_again() {
        let (address, _stop, _task) = open(Limits::default()).await;
        let answer = rest(said(address, "GET / HTTP/1.1\r\nHost: x\r\n\r\n").await).await;
        assert!(answer.contains("here"), "{answer}");
        assert!(
            answer.to_lowercase().contains("connection: close"),
            "{answer}"
        );
    }

    #[tokio::test]
    async fn an_answer_may_take_longer_than_the_head_of_its_request() {
        let limits = Limits {
            head: Duration::from_millis(200),
            ..Limits::default()
        };
        let (address, _stop, _task) = open(limits).await;
        let slow = "GET /slow HTTP/1.1\r\nHost: x\r\n\r\n";
        assert!(rest(said(address, slow).await).await.contains("at last"));
    }

    #[tokio::test]
    async fn a_connection_has_an_end_even_when_its_body_never_comes() {
        let limits = Limits {
            life: Duration::from_millis(200),
            ending: Duration::from_millis(200),
            ..Limits::default()
        };
        let (address, _stop, _task) = open(limits).await;
        let slow = "POST /body HTTP/1.1\r\nHost: x\r\nContent-Length: 9\r\n\r\n1234";
        assert!(!rest(said(address, slow).await).await.contains("read"));
    }

    #[tokio::test]
    async fn a_place_comes_back_when_its_connection_ends() {
        let limits = Limits {
            places: 1,
            ..Limits::default()
        };
        let (address, _stop, _task) = open(limits).await;
        let first = said(address, "").await;
        assert_eq!(rest(said(address, "").await).await, "", "no place left");
        drop(first);
        let ask = "GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
        let served = tokio::time::timeout(SOON, async {
            loop {
                if let Ok(mut stream) = TcpStream::connect(address).await
                    && stream.write_all(ask.as_bytes()).await.is_ok()
                    && rest(stream).await.contains("here")
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        served.await.expect("the place is free again");
    }

    #[tokio::test]
    async fn stopping_frees_the_port_and_lets_nothing_wait() {
        let (address, stop, task) = open(Limits::default()).await;
        let idle = said(address, "GET / HTTP/1.1\r\nHost: x\r\n\r\n").await;
        stop.send(true).expect("open");
        let ended = tokio::time::timeout(SOON, task).await;
        ended.expect("at once").expect("no panic");
        rest(idle).await;
        assert!(TcpListener::bind(address).await.is_ok());
    }
}
