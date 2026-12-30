//! The local service as seen by the desktop app: connect to it, or start it (spec §3, §14).
//!
//! At start-up the app probes `GET /health`. A service that answers is used as is (it may have
//! been started from a terminal). Otherwise, when a root folder is known (`HONEYPOT_ROOT` or the
//! machine settings), the app starts `honeypot serve` as a supervised child: same binary as the
//! CLI, found next to the desktop exe, then on the `PATH`, then in the dev build folder. The
//! child is attached to a Job Object (`honeypot-process`): it never outlives the app, even after
//! a crash ("zéro processus orphelin"). Its output goes to `<data>/logs/service.log`; the last
//! lines explain a failed start.
//!
//! With `--url`, the app is only attached to a service: see [`attached`].
//!
//! No UI here: the shell reads [`Supervisor::state`] on each tick and draws it.

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use honeypot_process::{SpawnSpec, SupervisedChild, find_program};
use honeypot_store::{DataLayout, MachineSettings};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

use honeypot_client::http::{DEFAULT_PORT, ServiceAddress};
use honeypot_client::machine::MachineInfo;

mod attached;

/// Longest wait for a started service to answer.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest wait for a service to stop after `POST /shutdown`.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest wait for its process to end after that: it lets its agents finish what they write (7 s).
const EXIT_TIMEOUT: Duration = Duration::from_secs(12);
/// Health probes of a running service.
const WATCH_EVERY: Duration = Duration::from_secs(3);
/// Failed probes in a row before the service is reported down.
const WATCH_MISSES: u32 = 3;
/// Lines of the service output kept for the failure reason.
const TAIL_LINES: usize = 12;

/// What the app knows of the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceState {
    /// Probing, starting or restarting.
    Connecting,
    /// The service answers. `managed`: the app started it (and stops it on quit).
    Running { managed: bool },
    /// No service and no root folder: first launch, the onboarding screen.
    NeedsRoot,
    /// The service cannot be reached or started.
    Failed(Failure),
}

/// Why the service is not there. Translated by the screen (`ui.service.failure.*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// No `honeypot` binary next to the app, on the `PATH` or in the dev build folder.
    NoBinary,
    /// The process could not be started (the OS error).
    Spawn(String),
    /// The process ended before it answered: its last output lines.
    Exited(String),
    /// It did not answer in time.
    Timeout,
    /// A service that answered stopped answering.
    Lost,
    /// Attached: no HoneyPot service answers at this address.
    Unreachable(String),
    /// Attached: the service does not know the key of `--token`.
    KeyRefused,
    /// Attached: the service (its version) is older than the app, and must be updated.
    ServiceTooOld(String),
    /// Attached: the service (its version) is newer than the app.
    AppTooOld(String),
    /// A running service did not stop for a restart.
    StopRefused,
    /// A service answers, but refuses the app's token: it runs on another data folder.
    TokenRefused,
}

/// What the user can act on, behind a [`Failure`]: the connection screen names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// Another program holds the port (or a HoneyPot service still starting).
    PortBusy,
    /// No `honeypot` program to start.
    ServiceNotFound,
    /// The service refuses the app's token.
    TokenRefused,
    /// The service the app is attached to cannot be used now.
    Attached,
    /// Anything else: the screen gives the detail and the log.
    Other,
}

impl Failure {
    pub fn cause(&self) -> Cause {
        match self {
            Self::Exited(output) if port_in_use(output) => Cause::PortBusy,
            Self::NoBinary => Cause::ServiceNotFound,
            Self::TokenRefused => Cause::TokenRefused,
            Self::Unreachable(_)
            | Self::KeyRefused
            | Self::ServiceTooOld(_)
            | Self::AppTooOld(_) => Cause::Attached,
            _ => Cause::Other,
        }
    }
}

/// `true` when the service output says its port is taken (`os error 10048` on Windows,
/// `EADDRINUSE` elsewhere).
fn port_in_use(output: &str) -> bool {
    let output = output.to_lowercase();
    [
        "os error 10048",
        "os error 98)",
        "os error 48)",
        "address already in use",
        "address in use",
        "addrinuse",
    ]
    .iter()
    .any(|needle| output.contains(needle))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts, watches and stops the service. Cheap to clone.
#[derive(Clone)]
pub struct Supervisor {
    inner: Arc<Inner>,
}

struct Inner {
    state: Mutex<ServiceState>,
    /// The app only connects to this service (`attached.rs`).
    attached: bool,
    /// The machine of an attached service.
    machine: Mutex<Option<MachineInfo>>,
    /// `None` for a fixed state (mock mode, `--screen` previews).
    live: Option<Live>,
}

struct Live {
    address: ServiceAddress,
    layout: Option<DataLayout>,
    runtime: tokio::runtime::Runtime,
    http: reqwest::Client,
    child: Mutex<Option<SupervisedChild>>,
    tail: Arc<Mutex<VecDeque<String>>>,
    /// A start, stop or restart is on its way: one at a time, and no watch meanwhile.
    busy: AtomicBool,
}

impl Live {
    fn token(&self) -> String {
        let fixed = self.address.token.clone();
        fixed.unwrap_or_else(|| read_token(self.address.token_file.as_deref()))
    }
}

impl Supervisor {
    /// The real supervisor of the service at `address`, with the data folder `layout`.
    pub fn new(address: ServiceAddress, layout: Option<DataLayout>) -> Self {
        Self::watching(address, layout, false)
    }

    /// Only connects to the service at `address`: never starts, restarts or stops it.
    pub fn attached(address: ServiceAddress) -> Self {
        Self::watching(address, None, true)
    }

    fn watching(address: ServiceAddress, layout: Option<DataLayout>, attached: bool) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("honeypot-supervisor")
            .enable_all()
            .build()
            .expect("tokio runtime of the supervisor");
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(1))
            .timeout(Duration::from_secs(3))
            .build()
            .expect("HTTP client");
        let supervisor = Self {
            inner: Arc::new(Inner {
                state: Mutex::new(ServiceState::Connecting),
                attached,
                machine: Mutex::new(None),
                live: Some(Live {
                    address,
                    layout,
                    runtime,
                    http,
                    child: Mutex::new(None),
                    tail: Arc::new(Mutex::new(VecDeque::new())),
                    busy: AtomicBool::new(false),
                }),
            }),
        };
        supervisor.spawn_watch();
        supervisor
    }

    /// A supervisor that only shows `state` (mock mode), attached to `machine` when there is one.
    /// A start makes it `Running`.
    pub fn fixed(state: ServiceState, machine: Option<MachineInfo>) -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(state),
                attached: machine.is_some(),
                machine: Mutex::new(machine),
                live: None,
            }),
        }
    }

    /// `false` for a fixed state (mock mode): nothing is written, nothing is started.
    pub fn is_live(&self) -> bool {
        self.inner.live.is_some()
    }

    /// The address of the service (`None` in mock mode).
    pub fn url(&self) -> Option<String> {
        self.inner.live.as_ref().map(|l| l.address.base_url.clone())
    }

    pub fn state(&self) -> ServiceState {
        lock(&self.inner.state).clone()
    }

    fn set(&self, state: ServiceState) {
        *lock(&self.inner.state) = state;
    }

    /// Connects to the service, or starts it. Returns at once; [`Self::state`] follows.
    pub fn start(&self) {
        self.in_background(|this, live| this.ensure_running(live));
    }

    /// Stops the service (`POST /shutdown`), then starts it again: after a change of root
    /// folder. A service started from a terminal stops too, and comes back as a child. An
    /// attached service is left alone.
    pub fn restart(&self) {
        if self.is_attached() {
            return;
        }
        self.in_background(|this, live| {
            if this.stop_now(live) {
                this.ensure_running(live);
            } else {
                this.set(ServiceState::Failed(Failure::StopRefused));
            }
        });
    }

    /// On quit: stops the service the app started, cleanly if it can. Blocks a few seconds at
    /// most. A service the app did not start is left running.
    pub fn shutdown_managed(&self) {
        let Some(live) = &self.inner.live else {
            return;
        };
        if lock(&live.child).is_none() {
            return;
        }
        live.busy.store(true, Ordering::SeqCst);
        let _guard = live.runtime.enter();
        self.stop_now(live);
    }

    /// The app closes for an update: stops the service, whoever started it, since its program is
    /// replaced too. Blocks a few seconds. `false`: it still answers.
    pub fn stop_for_update(&self) -> bool {
        let Some(live) = self.inner.live.as_ref().filter(|_| !self.is_attached()) else {
            return true;
        };
        // Until the app closes, a service that is gone is no news.
        live.busy.store(true, Ordering::SeqCst);
        let _guard = live.runtime.enter();
        self.stop_now(live)
    }

    /// The update did not start after all.
    pub fn start_again(&self) {
        if let Some(live) = &self.inner.live {
            live.busy.store(false, Ordering::SeqCst);
        }
        self.start();
    }

    fn in_background(&self, job: impl FnOnce(&Self, &Live) + Send + 'static) {
        let Some(live) = &self.inner.live else {
            let managed = !self.is_attached();
            self.set(ServiceState::Running { managed });
            return;
        };
        if live.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        self.set(ServiceState::Connecting);
        let this = self.clone();
        std::thread::spawn(move || {
            if let Some(live) = &this.inner.live {
                let _guard = live.runtime.enter();
                job(&this, live);
                live.busy.store(false, Ordering::SeqCst);
            }
        });
    }

    fn healthy(&self, live: &Live) -> bool {
        let url = format!("{}/health", live.address.base_url);
        live.runtime.block_on(async {
            match live.http.get(&url).send().await {
                Ok(response) => response.status().is_success(),
                Err(_) => false,
            }
        })
    }

    /// `false` only when the service answers 401 to the app's token (any other answer, or no
    /// answer, is left to the client).
    fn token_accepted(&self, live: &Live) -> bool {
        let token = live.token();
        let url = format!("{}/api/v1/settings", live.address.base_url);
        live.runtime.block_on(async {
            match live.http.get(&url).bearer_auth(token).send().await {
                Ok(response) => response.status() != reqwest::StatusCode::UNAUTHORIZED,
                Err(_) => true,
            }
        })
    }

    fn ensure_running(&self, live: &Live) {
        if self.is_attached() {
            let state = self.look(live);
            self.set(state);
            return;
        }
        if self.healthy(live) {
            // A service started elsewhere (another data folder) may not know the app's token.
            if !self.token_accepted(live) {
                self.set(ServiceState::Failed(Failure::TokenRefused));
                return;
            }
            let managed = lock(&live.child).is_some();
            self.set(ServiceState::Running { managed });
            return;
        }
        let Some(port) = local_port(&live.address.base_url) else {
            // Not an address the app can start a service on.
            let url = live.address.base_url.clone();
            self.set(ServiceState::Failed(Failure::Unreachable(url)));
            return;
        };
        if !root_is_known(live.layout.as_ref()) {
            self.set(ServiceState::NeedsRoot);
            return;
        }
        let Some(binary) = find_service_binary() else {
            self.set(ServiceState::Failed(Failure::NoBinary));
            return;
        };
        let state = self.spawn_and_wait(live, &binary, port);
        self.set(state);
    }

    fn spawn_and_wait(&self, live: &Live, binary: &Path, port: u16) -> ServiceState {
        let mut spec = SpawnSpec::new(binary)
            .arg("serve")
            .arg("--port")
            .arg(port.to_string())
            // Its messages (a failed start) in the language of the app.
            .env("HONEYPOT_LANG", honeypot_i18n::current_locale());
        if let Some(layout) = &live.layout {
            spec = spec.arg("--data-dir").arg(layout.root());
        }
        let _guard = live.runtime.enter();
        let mut child = match SupervisedChild::spawn(&spec) {
            Ok(child) => child,
            Err(e) => return ServiceState::Failed(Failure::Spawn(e.to_string())),
        };
        drop(child.stdin.take());
        lock(&live.tail).clear();
        let log = live.layout.as_ref().map(DataLayout::service_log);
        if let Some(out) = child.stdout.take() {
            live.runtime
                .spawn(drain(out, log.clone(), Arc::clone(&live.tail)));
        }
        if let Some(err) = child.stderr.take() {
            live.runtime.spawn(drain(err, log, Arc::clone(&live.tail)));
        }
        *lock(&live.child) = Some(child);

        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            if self.healthy(live) {
                return ServiceState::Running { managed: true };
            }
            let exited = lock(&live.child)
                .as_mut()
                .is_none_or(|c| matches!(c.try_wait(), Ok(Some(_))));
            if exited {
                *lock(&live.child) = None;
                // Let the drain tasks read the last lines.
                std::thread::sleep(Duration::from_millis(200));
                let tail: Vec<String> = lock(&live.tail).iter().cloned().collect();
                return ServiceState::Failed(Failure::Exited(last_lines(&tail)));
            }
            if Instant::now() > deadline {
                if let Some(mut child) = lock(&live.child).take() {
                    child.kill_tree();
                }
                return ServiceState::Failed(Failure::Timeout);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Asks the service to stop and waits; kills the child if it does not. `false` when a
    /// service the app did not start is still answering.
    fn stop_now(&self, live: &Live) -> bool {
        if self.healthy(live) {
            let token = live.token();
            let url = format!("{}/api/v1/shutdown", live.address.base_url);
            let _ = live.runtime.block_on(
                live.http
                    .post(&url)
                    .bearer_auth(token)
                    .json(&serde_json::json!({}))
                    .send(),
            );
        }
        let deadline = Instant::now() + STOP_TIMEOUT;
        while self.healthy(live) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
        }
        if let Some(mut child) = lock(&live.child).take() {
            let _guard = live.runtime.enter();
            let stopped = live.runtime.block_on(async {
                tokio::time::timeout(EXIT_TIMEOUT, child.wait())
                    .await
                    .is_ok()
            });
            if !stopped {
                child.kill_tree();
            }
        }
        !self.healthy(live)
    }

    /// Watches a running service: a service that stops answering is reported. An attached one
    /// is watched all the time, to come back by itself.
    fn spawn_watch(&self) {
        let this = self.clone();
        std::thread::Builder::new()
            .name("honeypot-service-watch".into())
            .spawn(move || {
                let mut misses = 0;
                loop {
                    std::thread::sleep(WATCH_EVERY);
                    let Some(live) = &this.inner.live else {
                        return;
                    };
                    let _guard = live.runtime.enter();
                    let running = matches!(this.state(), ServiceState::Running { .. });
                    if live.busy.load(Ordering::SeqCst) || (!running && !this.is_attached()) {
                        misses = 0;
                        continue;
                    }
                    if this.is_attached() {
                        let now = this.look(live);
                        let silent = matches!(now, ServiceState::Failed(Failure::Unreachable(_)));
                        misses = if silent { misses + 1 } else { 0 };
                        // One lost answer is not a cut.
                        if !(silent && running && misses < WATCH_MISSES)
                            && !live.busy.load(Ordering::SeqCst)
                        {
                            this.set(now);
                        }
                        continue;
                    }
                    if this.healthy(live) {
                        misses = 0;
                        continue;
                    }
                    misses += 1;
                    if misses >= WATCH_MISSES && !live.busy.load(Ordering::SeqCst) {
                        misses = 0;
                        let exited = lock(&live.child)
                            .as_mut()
                            .is_some_and(|c| matches!(c.try_wait(), Ok(Some(_))));
                        let failure = if exited {
                            *lock(&live.child) = None;
                            let tail: Vec<String> = lock(&live.tail).iter().cloned().collect();
                            Failure::Exited(last_lines(&tail))
                        } else {
                            Failure::Lost
                        };
                        this.set(ServiceState::Failed(failure));
                    }
                }
            })
            .ok();
    }
}

/// Copies the output of the service to its log file and keeps the last lines.
async fn drain(
    stream: impl AsyncRead + Unpin,
    log: Option<PathBuf>,
    tail: Arc<Mutex<VecDeque<String>>>,
) {
    let mut file = log.and_then(|path| {
        std::fs::create_dir_all(path.parent()?).ok()?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()
    });
    let mut lines = BufReader::new(stream).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if let Some(file) = file.as_mut() {
            let _ = writeln!(file, "{line}");
        }
        let line = strip_ansi(&line);
        if line.trim().is_empty() {
            continue;
        }
        let mut tail = lock(&tail);
        if tail.len() == TAIL_LINES {
            tail.pop_front();
        }
        tail.push_back(line);
    }
}

/// The reason of a failed start: the `Error:` line when there is one, else the last lines.
pub fn last_lines(tail: &[String]) -> String {
    if let Some(error) = tail.iter().rev().find(|l| l.starts_with("Error:")) {
        return error.trim_start_matches("Error:").trim().to_owned();
    }
    let start = tail.len().saturating_sub(3);
    tail[start..].join("\n")
}

/// Log lines of `tracing` carry color codes.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn read_token(file: Option<&Path>) -> String {
    file.and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| t.trim().to_owned())
        .unwrap_or_default()
}

/// The port of a service URL on this machine; `None` for another host.
pub fn local_port(base_url: &str) -> Option<u16> {
    let rest = base_url
        .strip_prefix("http://")
        .or_else(|| base_url.strip_prefix("https://"))?;
    let host_port = rest.split('/').next().unwrap_or_default();
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (host_port, DEFAULT_PORT),
    };
    matches!(host, "127.0.0.1" | "localhost" | "[::1]").then_some(port)
}

/// The data folder of the service: `HONEYPOT_DATA_DIR`, else the user data folder (same rule
/// as the CLI and [`ServiceAddress::discover`]).
pub fn data_layout() -> Option<DataLayout> {
    std::env::var_os("HONEYPOT_DATA_DIR")
        .filter(|d| !d.is_empty())
        .map(DataLayout::new)
        .or_else(DataLayout::default_location)
}

/// `HONEYPOT_ROOT`, or a root folder saved in the machine settings.
pub fn root_is_known(layout: Option<&DataLayout>) -> bool {
    if std::env::var_os("HONEYPOT_ROOT").is_some_and(|v| !v.is_empty()) {
        return true;
    }
    layout
        .and_then(|l| MachineSettings::load(l).ok())
        .is_some_and(|s| s.root.is_some())
}

/// File name of the CLI binary.
fn binary_name() -> &'static str {
    if cfg!(windows) {
        "honeypot.exe"
    } else {
        "honeypot"
    }
}

/// The `honeypot` binary: next to the desktop exe, then on the `PATH`, then the dev build of
/// the main workspace (`src/target/{debug,release}`).
pub fn find_service_binary() -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(binary_name())))
        .filter(|p| p.is_file());
    beside.or_else(|| find_program("honeypot")).or_else(|| {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        ["debug", "release"]
            .iter()
            .map(|profile| target.join(profile).join(binary_name()))
            .find(|p| p.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_urls_have_a_port_to_start_on() {
        assert_eq!(local_port("http://127.0.0.1:7420"), Some(7420));
        assert_eq!(local_port("http://localhost"), Some(DEFAULT_PORT));
        assert_eq!(local_port("http://localhost:9000/"), Some(9000));
        assert_eq!(local_port("http://192.168.1.4:7420"), None);
        assert_eq!(local_port("nonsense"), None);
    }

    #[test]
    fn the_failure_reason_is_the_error_line() {
        let tail = vec![
            "\u{1b}[32mINFO\u{1b}[0m starting".to_owned(),
            "Error: No root folder.".to_owned(),
        ];
        assert_eq!(last_lines(&tail), "No root folder.");
        assert_eq!(strip_ansi(&tail[0]), "INFO starting");
        let plain = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(last_lines(&plain), "a\nb");
    }

    #[test]
    fn each_failure_names_its_cause() {
        let exited = |s: &str| Failure::Exited(s.to_string());
        assert_eq!(
            exited("listening on 127.0.0.1:7420\n  Une seule utilisation (os error 10048)").cause(),
            Cause::PortBusy
        );
        assert_eq!(
            exited("Address already in use (os error 98)").cause(),
            Cause::PortBusy
        );
        assert_eq!(exited("invalid root folder").cause(), Cause::Other);
        assert_eq!(Failure::NoBinary.cause(), Cause::ServiceNotFound);
        assert_eq!(Failure::TokenRefused.cause(), Cause::TokenRefused);
        assert_eq!(Failure::Timeout.cause(), Cause::Other);
        assert_eq!(Failure::KeyRefused.cause(), Cause::Attached);
    }

    #[test]
    fn a_fixed_supervisor_starts_at_once() {
        let supervisor = Supervisor::fixed(ServiceState::NeedsRoot, None);
        assert_eq!(supervisor.state(), ServiceState::NeedsRoot);
        supervisor.start();
        assert_eq!(supervisor.state(), ServiceState::Running { managed: true });
    }

    /// The real `honeypot serve` (dev build of the main workspace), started, then stopped on
    /// quit. Skipped when that binary is not built.
    #[test]
    fn starts_and_stops_the_real_service() {
        let Some(binary) = find_service_binary() else {
            eprintln!("skipped: no honeypot binary (cargo build in src/)");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path().join("data"));
        let root = dir.path().join("root");
        honeypot_config::scaffold_root(&root).unwrap();
        crate::setup::save_root(&layout, &root, None).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let address = ServiceAddress {
            base_url: format!("http://127.0.0.1:{port}"),
            token: None,
            token_file: Some(layout.api_token_file()),
        };
        let supervisor = Supervisor::new(address, Some(layout.clone()));
        supervisor.start();
        let deadline = Instant::now() + START_TIMEOUT + Duration::from_secs(5);
        while supervisor.state() == ServiceState::Connecting && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(
            supervisor.state(),
            ServiceState::Running { managed: true },
            "{}",
            binary.display()
        );
        assert!(layout.service_log().is_file());
        let live = supervisor.inner.live.as_ref().unwrap();
        supervisor.shutdown_managed();
        assert!(!supervisor.healthy(live));
        assert!(lock(&live.child).is_none());
    }

    #[test]
    fn the_root_comes_from_the_settings_file() {
        let dir = tempfile::tempdir().unwrap();
        let layout = DataLayout::new(dir.path());
        if std::env::var_os("HONEYPOT_ROOT").is_some() {
            return;
        }
        assert!(!root_is_known(Some(&layout)));
        let settings = MachineSettings {
            root: Some(dir.path().join("root")),
            ..MachineSettings::default()
        };
        settings.save(&layout).unwrap();
        assert!(root_is_known(Some(&layout)));
    }
}
