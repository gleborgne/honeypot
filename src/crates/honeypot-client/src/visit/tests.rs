use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use super::*;
use crate::http::ServiceAddress;

/// The JSON at the end of a request. Its keys have no order to rely on: `serde_json` sorts them or
/// not depending on what else is built (GPUI asks it to keep the order of insertion).
pub(crate) fn body_of(request: &str) -> serde_json::Value {
    // After the request line, which `serve` puts first; a body alone is read as it is.
    let body = match request.split_once('\n') {
        Some((line, body)) if line.contains(" HTTP/") || line.contains(" /api/") => body,
        _ => request,
    };
    serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {request}"))
}

/// Answers one request on loopback and returns what was asked: request line and body.
pub(crate) fn serve(status: &str, body: &str) -> (HttpClient, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let reply = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut read = Vec::new();
        let mut chunk = [0; 1024];
        loop {
            let n = stream.read(&mut chunk).unwrap();
            read.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&read).into_owned();
            let Some((head, sent)) = text.split_once("\r\n\r\n") else {
                assert!(n > 0, "the request was cut");
                continue;
            };
            let length = head
                .lines()
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if sent.len() >= length || n == 0 {
                stream.write_all(reply.as_bytes()).unwrap();
                let line = head.lines().next().unwrap_or_default();
                return format!("{line}\n{sent}");
            }
        }
    });
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://127.0.0.1:{port}"),
        token: Some("t".into()),
        token_file: None,
    });
    (client, server)
}

const MARK: &str = "2026-12-24T17:40:00Z";

fn mark() -> Timestamp {
    MARK.parse().unwrap()
}

#[test]
fn the_visit_is_read_with_the_tasks_opened_since() {
    let body = format!(
        r#"{{"mark":"{MARK}","present_at":"2026-12-25T08:00:00Z",
            "opened":{{"t1":"2026-12-25T07:59:00Z"}}}}"#
    );
    let (client, server) = serve("200 OK", &body);
    let visit = client.visit().unwrap().unwrap();
    assert_eq!(visit.mark, mark());
    assert!(!visit.is_new(&"t1".into(), "2026-12-25T07:00:00Z".parse().unwrap()));
    assert!(visit.is_new(&"t2".into(), "2026-12-25T07:00:00Z".parse().unwrap()));
    assert!(server.join().unwrap().starts_with("GET /api/v1/visit HTTP"));
}

#[test]
fn seen_answers_the_mark_it_replaces_in_every_shape() {
    // The first one is what the service sends: `mark` is the new one there.
    let whole = format!(
        r#"{{"mark":"2026-12-25T09:00:00Z","present_at":null,"opened":{{}},"old_mark":"{MARK}"}}"#
    );
    let alone = format!("\"{MARK}\"");
    for body in [whole, alone, format!(r#"{{"mark":"{MARK}"}}"#)] {
        let (client, server) = serve("200 OK", &body);
        assert_eq!(client.seen().unwrap(), Some(mark()), "{body}");
        let asked = server.join().unwrap();
        assert!(asked.starts_with("POST /api/v1/visit/seen "), "{asked}");
    }
    let (client, _server) = serve("200 OK", "{}");
    assert!(matches!(client.seen(), Err(ClientError::BadResponse(_))));
}

#[test]
fn the_mark_goes_back_and_an_opened_task_is_said() {
    let (client, server) = serve("204 No Content", "");
    client.put_visit(mark()).unwrap();
    let asked = server.join().unwrap();
    assert!(asked.starts_with("PUT /api/v1/visit "), "{asked}");
    assert!(
        asked.ends_with(&format!(r#"{{"mark":"{MARK}"}}"#)),
        "{asked}"
    );
    let (client, server) = serve("204 No Content", "");
    client.task_opened(&"t 1/x".into()).unwrap();
    let asked = server.join().unwrap();
    assert!(
        asked.starts_with("POST /api/v1/tasks/t%201%2Fx/opened "),
        "{asked}"
    );
}

#[test]
fn a_service_without_a_mark_is_no_error() {
    let old = || serve("404 Not Found", r#"{"error":"not_found"}"#).0;
    assert_eq!(old().visit().unwrap(), None);
    assert_eq!(old().seen().unwrap(), None);
    old().present().unwrap();
    old().task_opened(&"t1".into()).unwrap();
    // There is nothing to put back: this one is only called after `seen` gave a mark.
    assert!(old().put_visit(mark()).is_err());
}

#[test]
fn another_failure_is_said() {
    let (client, _server) = serve("500 Internal Server Error", "{}");
    assert!(client.visit().is_err());
}

#[test]
fn the_demo_moves_its_mark_and_puts_it_back() {
    let client = crate::mock::MockClient::new();
    let before = client.visit().unwrap().unwrap();
    let old = client.seen().unwrap().unwrap();
    assert_eq!(old, before.mark);
    let moved = client.visit().unwrap().unwrap();
    assert!(moved.mark > old);
    client.put_visit(old).unwrap();
    assert_eq!(client.visit().unwrap().unwrap(), before);
    client.task_opened(&"t-dates".into()).unwrap();
    let opened = client.visit().unwrap().unwrap();
    assert!(!opened.is_new(&"t-dates".into(), before.present_at));
    assert!(opened.opened.contains_key(&TaskId::from("t-dates")));
}

/// Waits for what another thread does, 10 s at most.
fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if ready() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("{what}");
}

#[test]
fn the_last_visit_stays_when_the_service_is_cut() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (cut, refused) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicUsize::new(0)),
    );
    let (is_cut, count) = (Arc::clone(&cut), Arc::clone(&refused));
    thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0; 2048];
            let n = stream.read(&mut request).unwrap_or(0);
            let asked = String::from_utf8_lossy(&request[..n]).into_owned();
            let visit = asked.starts_with("GET /api/v1/visit ");
            if is_cut.load(Ordering::SeqCst) {
                count.fetch_add(usize::from(visit), Ordering::SeqCst);
                continue;
            }
            let (status, body) = match visit {
                true => (
                    "200 OK",
                    format!(r#"{{"mark":"{MARK}","present_at":"{MARK}"}}"#),
                ),
                false => ("404 Not Found", "{}".to_owned()),
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                 connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let http = Arc::new(HttpClient::new(ServiceAddress {
        base_url: format!("http://127.0.0.1:{port}"),
        token: Some("t".into()),
        token_file: None,
    }));
    let cached = CachedClient::new(http);
    let known = |client: &CachedClient| client.visit().ok().flatten().map(|v| v.mark);
    wait_for("no visit", || known(&cached).is_some());
    cut.store(true, Ordering::SeqCst);
    cached.read_again();
    wait_for("no second read", || {
        assert_eq!(known(&cached), Some(mark()));
        refused.load(Ordering::SeqCst) > 0
    });
    thread::sleep(Duration::from_millis(100));
    assert_eq!(known(&cached), Some(mark()));
}

#[test]
fn an_opened_task_is_read_again_through_the_cache() {
    let cached = CachedClient::new(Arc::new(crate::mock::MockClient::new()));
    let opened = |id: &str| {
        let visit = cached.visit().ok().flatten();
        visit.is_some_and(|v| v.opened.contains_key(&TaskId::from(id)))
    };
    wait_for("no visit", || opened("t-csv"));
    assert!(!opened("t-dates"));
    cached.task_opened(&"t-dates".into()).unwrap();
    wait_for("not read again", || opened("t-dates"));
    let old = cached.seen().unwrap().unwrap();
    wait_for("the mark did not move", || {
        cached.visit().unwrap().unwrap().mark > old
    });
}
