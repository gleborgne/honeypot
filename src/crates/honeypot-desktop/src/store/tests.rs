//! What a window asks of the service: the real requests, taken by a small server.

use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use honeypot_client::ServiceClient;
use honeypot_client::cache::CachedClient;
use honeypot_client::http::{HttpClient, ServiceAddress};
use honeypot_client::mock::MockClient;
use honeypot_client::mock::board::BIG_TASK;
use honeypot_core::TaskId;

use super::Store;

/// What only the main window shows. The counters have no path of their own ([`counters`]).
pub const MAIN_ONLY: [&str; 4] = ["/accounts", "/concierge", "/tries", "/visit"];

/// A service that refuses everything, and the paths it was asked for.
pub struct Asked(Arc<Mutex<Vec<String>>>);

impl Asked {
    pub fn listen() -> (Self, Arc<dyn ServiceClient>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let paths = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&paths);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let Some(Ok(first)) = lines.next() else {
                    continue;
                };
                while lines
                    .next()
                    .is_some_and(|line| line.is_ok_and(|l| !l.is_empty()))
                {}
                let path = first.split(' ').nth(1).unwrap_or_default();
                kept.lock().unwrap().push(path.to_owned());
                let _ = stream.write_all(
                    b"HTTP/1.1 500 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        let client = HttpClient::new(ServiceAddress {
            base_url,
            token: Some("t".into()),
            token_file: None,
        });
        (Self(paths), Arc::new(client))
    }

    /// Asked since the last call.
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

pub fn has(paths: &[String], end: &str) -> bool {
    paths.iter().any(|path| path.ends_with(end))
}

/// How many times the counters were asked: they are worked out from the kanban, which is asked once
/// more for them.
pub fn counters(paths: &[String]) -> usize {
    let asked = |part: &str| paths.iter().filter(|path| path.contains(part)).count();
    asked("/kanban") - asked("/inbox")
}

#[test]
fn the_window_of_a_task_does_not_ask_what_only_the_main_one_shows() {
    let (asked, client) = Asked::listen();
    let main = Store::new(Arc::new(MockClient::new()));
    let mut main = main.asking(Arc::clone(&client));
    let mut beside = main.beside(&TaskId::from(BIG_TASK));

    main.refresh();
    let paths = asked.take();
    for path in MAIN_ONLY
        .iter()
        .chain(&["/tasks?include_closed=true", "/inbox"])
    {
        assert!(
            has(&paths, path),
            "{path} is asked by the main window: {paths:?}"
        );
    }
    assert_eq!(counters(&paths), 1, "{paths:?}");

    beside.refresh();
    let paths = asked.take();
    for path in MAIN_ONLY {
        assert!(!has(&paths, path), "{path} is of no use: {paths:?}");
    }
    assert_eq!(counters(&paths), 0, "{paths:?}");
    for path in [
        "/kanban?activity=true",
        "/tasks?include_closed=true",
        "/inbox",
    ] {
        assert!(has(&paths, path), "{path} is shown: {paths:?}");
    }

    // The one exception: the page shows what is left of the accounts.
    beside.needs_accounts = true;
    beside.refresh();
    let paths = asked.take();
    assert!(has(&paths, "/accounts"));
    assert!(!has(&paths, "/concierge"));
    assert_eq!(counters(&paths), 0, "{paths:?}");
}

#[test]
fn a_window_beside_knows_its_task_at_once_and_has_the_same_client() {
    let client: Arc<dyn ServiceClient> = Arc::new(MockClient::new());
    let main = Store::new(Arc::clone(&client));
    let task = TaskId::from(BIG_TASK);
    let beside = main.beside(&task);
    assert!(Arc::ptr_eq(&beside.client, &client));
    assert_eq!(beside.board_task(&task), main.board_task(&task));
    assert!(beside.board_task(&task).is_some());
}

#[test]
fn an_empty_board_says_nothing_before_it_is_read() {
    let (_asked, client) = Asked::listen();
    let mut store = Store::new(Arc::new(CachedClient::new(client)));
    assert!(store.board_on_its_way(), "nobody answered yet");

    // A refusal is an answer: the banner of the outage says it, not grey cards for ever.
    let limit = Instant::now() + Duration::from_secs(10);
    while store.board_on_its_way() {
        assert!(Instant::now() < limit, "still on its way");
        std::thread::sleep(Duration::from_millis(5));
        store.refresh();
    }

    let store = Store::new(Arc::new(MockClient::new()));
    assert!(!store.board_on_its_way(), "there are cards to show");
}
