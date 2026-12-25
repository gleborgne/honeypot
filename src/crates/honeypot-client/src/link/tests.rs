use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::thread::JoinHandle;

use honeypot_core::API_VERSION;

use super::*;
use crate::ClientError;

const FAST: Pace = Pace {
    ready: Duration::from_millis(30),
    silent: Duration::from_millis(30),
};

/// A machine at the end of a tunnel: it says who it is, and has one task without notes.
struct FakeMachine {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeMachine {
    fn start(addr: Option<SocketAddr>, id: &'static str) -> Self {
        let listener = TcpListener::bind(addr.unwrap_or(([127, 0, 0, 1], 0).into())).unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                let Ok((mut stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut buffer = [0u8; 4096];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let text = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let (status, body) = if !text.to_lowercase().contains("bearer key") {
                    ("401 Unauthorized", String::new())
                } else if text.starts_with("GET /api/v1/info ") {
                    let info = serde_json::json!({
                        "version": "9.9.9",
                        "api": API_VERSION,
                        "machine": { "id": id, "name": id, "os": "linux" },
                    });
                    ("200 OK", info.to_string())
                } else if text.contains("/notes ") {
                    ("200 OK", "[]".to_owned())
                } else {
                    ("404 Not Found", String::new())
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        Self {
            addr,
            stop,
            thread: Some(thread),
        }
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for FakeMachine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn follow(url: &str, token: &str) -> MachineLink {
    MachineLink::follow(MachineId::from("tower"), url, token.into(), FAST)
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(40);
    while !done() {
        assert!(Instant::now() < deadline, "never: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for(link: &MachineLink, state: LinkState) {
    wait_until(&format!("{state:?}"), || link.view().state == state);
}

/// What the screens showed stays on screen while the machine is silent, and nothing is sent.
#[test]
fn a_silent_machine_keeps_what_was_read_and_comes_back() {
    let machine = FakeMachine::start(None, "tower");
    let addr = machine.addr;
    let link = follow(&machine.url(), "key");
    wait_for(&link, LinkState::Ready);
    let notes = || link.client.notes(&"t1".into());
    wait_until("the notes", || notes() == Ok(vec![]));

    drop(machine);
    wait_for(&link, LinkState::Broken(Trouble::Silent));
    let view = link.view();
    assert!(view.heard.is_some() && view.next_try.is_some());
    // Asked again: the fetch fails behind, the old value stays.
    for _ in 0..20 {
        assert_eq!(notes(), Ok(vec![]));
        thread::sleep(Duration::from_millis(5));
    }
    // Never read before: nothing to show, and no error either.
    for _ in 0..20 {
        let unread = link.client.notes(&"t2".into());
        assert_eq!(unread, Err(ClientError::Loading));
        thread::sleep(Duration::from_millis(5));
    }
    let sent = link.client.close_task(&"p".into(), &"t1".into());
    assert!(matches!(sent, Err(ClientError::Unavailable(_))));

    let _machine = FakeMachine::start(Some(addr), "tower");
    wait_for(&link, LinkState::Ready);
}

/// The tunnel leads to another machine: its tasks must not be taken for those of the first one.
#[test]
fn another_machine_at_the_same_address_is_refused() {
    let machine = FakeMachine::start(None, "laptop");
    let link = follow(&machine.url(), "key");
    let other = Trouble::OtherMachine("laptop".into());
    wait_for(&link, LinkState::Broken(other));
    let sent = link.client.close_task(&"p".into(), &"t1".into());
    assert!(matches!(sent, Err(ClientError::Unavailable(_))));
}

#[test]
fn a_refused_key_is_named() {
    let machine = FakeMachine::start(None, "tower");
    let link = follow(&machine.url(), "old");
    wait_for(&link, LinkState::Broken(Trouble::KeyRefused));
    let refused = look(&machine.url(), "old".into());
    assert_eq!(refused, Err(Trouble::KeyRefused));
    assert_eq!(look(&machine.url(), "key".into()).unwrap().name, "tower");
}

#[test]
fn trying_again_does_not_wait() {
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = free.local_addr().unwrap();
    drop(free);
    let slow = Pace {
        ready: Duration::from_secs(600),
        silent: Duration::from_secs(600),
    };
    let url = format!("http://{addr}");
    let link = MachineLink::follow("tower".into(), &url, "key".into(), slow);
    wait_for(&link, LinkState::Broken(Trouble::Silent));
    let _machine = FakeMachine::start(Some(addr), "tower");
    link.try_again();
    wait_for(&link, LinkState::Ready);
}
