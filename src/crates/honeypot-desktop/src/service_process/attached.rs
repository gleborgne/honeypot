//! A service the app only connects to (`--url`): on another machine behind a tunnel, or started
//! apart. Its life is not the app's: the app never starts, restarts or stops it. It keeps
//! looking for it, and comes back by itself when the service answers again.
//!
//! The address says nothing of the machine: `127.0.0.1` may be the mouth of an SSH tunnel.

use honeypot_client::machine::{MachineInfo, Outdated, ServiceInfo};

use super::{Failure, Live, ServiceState, Supervisor, lock};

impl Supervisor {
    /// `true` for a service whose life is not the app's.
    pub fn is_attached(&self) -> bool {
        self.inner.attached
    }

    /// The machine of an attached service, once it has answered.
    pub fn machine(&self) -> Option<MachineInfo> {
        lock(&self.inner.machine).clone()
    }

    /// Looks at the attached service once. Changes nothing there.
    pub(super) fn look(&self, live: &Live) -> ServiceState {
        let url = format!("{}/api/v1/info", live.address.base_url);
        let answer = live.runtime.block_on(async {
            let response = live
                .http
                .get(&url)
                .bearer_auth(live.token())
                .send()
                .await
                .ok()?;
            let status = response.status().as_u16();
            Some((status, response.text().await.ok()?))
        });
        match read_answer(answer, &live.address.base_url) {
            Ok(info) => {
                *lock(&self.inner.machine) = info.machine;
                ServiceState::Running { managed: false }
            }
            Err(failure) => ServiceState::Failed(failure),
        }
    }
}

/// What the answer of `GET /info` (its status and its body) says of the service.
fn read_answer(answer: Option<(u16, String)>, url: &str) -> Result<ServiceInfo, Failure> {
    let unreachable = || Failure::Unreachable(url.to_owned());
    let (status, body) = answer.ok_or_else(unreachable)?;
    match status {
        401 => return Err(Failure::KeyRefused),
        200 => {}
        _ => return Err(unreachable()),
    }
    let info: ServiceInfo = serde_json::from_str(&body).map_err(|_| unreachable())?;
    match info.outdated() {
        Some(Outdated::Service) => Err(Failure::ServiceTooOld(info.version)),
        Some(Outdated::App) => Err(Failure::AppTooOld(info.version)),
        None => Ok(info),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use honeypot_client::http::ServiceAddress;
    use honeypot_core::API_VERSION;

    use super::*;

    fn info(api: u32) -> String {
        serde_json::json!({
            "version": "9.9.9",
            "api": api,
            "machine": { "id": "m1", "name": "tower", "os": "linux" },
        })
        .to_string()
    }

    #[test]
    fn each_answer_has_its_reason() {
        let url = "http://127.0.0.1:7421";
        let read = |status: u16, body: &str| read_answer(Some((status, body.to_owned())), url);
        let unreachable = || Failure::Unreachable(url.to_owned());
        assert_eq!(read_answer(None, url), Err(unreachable()));
        // Something else than HoneyPot at the end of the tunnel.
        assert_eq!(read(200, "<html>"), Err(unreachable()));
        assert_eq!(read(404, ""), Err(unreachable()));
        assert_eq!(read(401, ""), Err(Failure::KeyRefused));
        assert_eq!(
            read(200, r#"{"version":"0.1.0"}"#),
            Err(Failure::ServiceTooOld("0.1.0".into()))
        );
        assert_eq!(
            read(200, &info(API_VERSION + 1)),
            Err(Failure::AppTooOld("9.9.9".into()))
        );
        assert!(read(200, &info(API_VERSION)).is_ok());
    }

    /// A service that writes down the requests it gets, and stops when its flag is dropped.
    struct FakeService {
        stop: Arc<std::sync::atomic::AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl FakeService {
        fn start(addr: SocketAddr, seen: Arc<Mutex<Vec<String>>>) -> Self {
            let listener = TcpListener::bind(addr).unwrap();
            listener.set_nonblocking(true).unwrap();
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = Arc::clone(&stop);
            let thread = std::thread::spawn(move || {
                while !flag.load(std::sync::atomic::Ordering::SeqCst) {
                    let Ok((mut stream, _)) = listener.accept() else {
                        std::thread::sleep(Duration::from_millis(10));
                        continue;
                    };
                    stream.set_nonblocking(false).unwrap();
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                    let mut buffer = [0u8; 4096];
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    let text = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    let first = text.lines().next().unwrap_or_default().to_owned();
                    lock(&seen).push(first);
                    let body = info(API_VERSION);
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            Self {
                stop,
                thread: Some(thread),
            }
        }
    }

    impl Drop for FakeService {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn wait_for(supervisor: &Supervisor, wanted: &ServiceState) {
        let deadline = Instant::now() + Duration::from_secs(40);
        while supervisor.state() != *wanted {
            assert!(Instant::now() < deadline, "still {:?}", supervisor.state());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The whole point: nothing the app does stops or starts an attached service, and the app
    /// comes back by itself. The address is a local one, as with a tunnel.
    #[test]
    fn an_attached_service_is_only_looked_at() {
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = free.local_addr().unwrap();
        drop(free);
        let url = format!("http://{addr}");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let supervisor = Supervisor::attached(ServiceAddress {
            base_url: url.clone(),
            token: Some("key".into()),
            token_file: None,
        });
        let running = ServiceState::Running { managed: false };
        let unreachable = ServiceState::Failed(Failure::Unreachable(url));

        supervisor.start();
        wait_for(&supervisor, &unreachable);
        assert_eq!(supervisor.machine(), None);

        let service = FakeService::start(addr, Arc::clone(&seen));
        wait_for(&supervisor, &running);
        assert_eq!(supervisor.machine().unwrap().name, "tower");

        supervisor.restart();
        supervisor.shutdown_managed();
        wait_for(&supervisor, &running);

        drop(service);
        wait_for(&supervisor, &unreachable);
        let _service = FakeService::start(addr, Arc::clone(&seen));
        wait_for(&supervisor, &running);

        let seen = lock(&seen);
        assert!(!seen.is_empty());
        assert!(
            seen.iter()
                .all(|line| line.is_empty() || line.starts_with("GET /api/v1/info ")),
            "{seen:?}"
        );
    }
}
