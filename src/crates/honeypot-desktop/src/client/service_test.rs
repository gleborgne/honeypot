//! The HTTP client against the real service, started in-process on a temporary data folder and a
//! free port, with the fake harness only (never a real LLM).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_harness::fake::{FakeHarness, FakeScript};
use honeypot_service::{HarnessSetup, Service, ServiceConfig};
use honeypot_store::DataLayout;

use super::http::{HttpClient, ServiceAddress};
use super::*;

const PROJECT: &str = "demo";
const TIMEOUT: Duration = Duration::from_secs(30);

const FAKE_AGENT: &str = "name: fake-analyst\nharness: fake\ninstructions: You write the plan.\n";
const FAKE_FLOW: &str = r#"
name: fake-flow
steps:
  - id: spec
    type: agent
    agent: fake-analyst
    input: task.md
    output: plan.md
  - id: plan-review
    type: human_gate
    kind: review
    show: plan.md
"#;
const FAKE_SCRIPT: &str = r#"
turns:
  - events:
      - { type: message, text: "Plan written." }
      - { type: tool_call, id: t1, name: write_artifact, input: { name: plan.md, content: "1. Print hello" } }
"#;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=HoneyPot Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?} failed");
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Root folder (example + fake agent and orchestration), git repository and data folder.
fn prepare(tmp: &Path) -> (PathBuf, DataLayout) {
    let repo = tmp.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "demo\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "initial"]);

    let root = tmp.join("root");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/root"),
        &root,
    );
    std::fs::write(root.join("agents/fake-analyst.yaml"), FAKE_AGENT).unwrap();
    std::fs::write(root.join("orchestrations/fake-flow.yaml"), FAKE_FLOW).unwrap();
    let repo_path = repo.display().to_string().replace('\\', "/");
    std::fs::write(
        root.join("projets").join(PROJECT).join("projet.yaml"),
        format!("name: Demo\nrepos:\n  - name: app\n    path: '{repo_path}'\n"),
    )
    .unwrap();
    (root, DataLayout::new(tmp.join("data")))
}

/// The service on its own thread and runtime; stopped cleanly when dropped.
struct Running {
    addr: SocketAddr,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Running {
    fn start(root: &Path, layout: DataLayout) -> Self {
        let mut registry = HarnessRegistry::new();
        let script = FakeScript::from_yaml(FAKE_SCRIPT).unwrap();
        registry.register_bridged(HarnessKind::Fake, Arc::new(FakeHarness::new(script)));
        let mut config = ServiceConfig::new(layout, root);
        config.addr = SocketAddr::from(([127, 0, 0, 1], 0));
        config.harnesses = HarnessSetup::Custom(registry);
        config.watch_root = false;

        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let service = rt.block_on(Service::start(config)).unwrap();
            ready_tx.send(service.addr).unwrap();
            let _ = stop_rx.recv();
            rt.block_on(service.shutdown()).unwrap();
        });
        let addr = ready_rx.recv_timeout(TIMEOUT).expect("service starts");
        Self {
            addr,
            stop: Some(stop_tx),
            thread: Some(thread),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Waits for an event matching `want`, ignoring the others.
fn wait_event(rx: &mpsc::Receiver<ServiceEvent>, want: impl Fn(&ServiceEvent) -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(event) if want(&event) => return,
            Ok(_) => {}
            Err(e) => panic!("no expected event: {e}"),
        }
    }
}

#[test]
fn lists_projects_and_follows_events_of_the_real_service() {
    let tmp = tempfile::tempdir().unwrap();
    let (root, layout) = prepare(tmp.path());
    let service = Running::start(&root, layout.clone());

    // Discovery as without flags: the token comes from the data folder.
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://{}", service.addr),
        token: None,
        token_file: Some(layout.api_token_file()),
    });
    let events = client.subscribe();
    wait_event(&events, |e| *e == ServiceEvent::Connected);

    // Projects are listed once added to HoneyPot.
    assert!(client.projects().unwrap().is_empty());
    assert!(add_project(service.addr, &layout));
    let projects = client.projects().unwrap();
    assert_eq!(projects.len(), 1, "{projects:?}");
    assert_eq!(projects[0].id.as_str(), PROJECT);
    assert_eq!(projects[0].repos, ["app"]);

    // A task created through the client shows on the board and as a live event.
    let task = client
        .create_task(NewTaskRequest {
            project: projects[0].id.clone(),
            title: "Say hello".into(),
            ticket: None,
            description: "Print hello on start.".into(),
            criteria: vec!["the greeting is printed".into()],
            attachments: Vec::new(),
            depends_on: None,
            launch: LaunchWhen::Now,
            options: LaunchOptions {
                orchestration: "fake-flow".into(),
                mode: WorkMode::Worktree,
                repos: Vec::new(),
            },
        })
        .unwrap();
    wait_event(&events, |e| *e == ServiceEvent::Changed);
    let cards = client.kanban().unwrap();
    assert!(cards.iter().any(|c| c.id == task), "{cards:?}");

    // The fake flow stops at its review gate: the decision reaches the inbox.
    let deadline = Instant::now() + TIMEOUT;
    let decision = loop {
        if let Some(found) = client.inbox().unwrap().into_iter().next() {
            break found;
        }
        assert!(Instant::now() < deadline, "no inbox item");
        wait_event(&events, |e| *e == ServiceEvent::Changed);
    };
    assert_eq!(decision.task, task);
    let view = client.execution(&task).unwrap().expect("an execution");
    assert_eq!(view.steps.len(), 2);
    assert!(!client.log(&view.id).unwrap().is_empty());

    drop(events);
    drop(client);
    drop(service);
}

/// `POST /projects` is not part of the client (no UI to add a project yet): plain HTTP here.
fn add_project(addr: SocketAddr, layout: &DataLayout) -> bool {
    let token = std::fs::read_to_string(layout.api_token_file()).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .post(format!("http://{addr}/api/v1/projects"))
            .bearer_auth(token.trim())
            .json(&serde_json::json!({ "id": PROJECT }))
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    })
}
