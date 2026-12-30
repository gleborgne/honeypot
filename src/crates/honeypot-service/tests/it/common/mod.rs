//! Test support: a copy of the example root folder with a fake agent and
//! orchestration, a temporary git repository, a temporary data folder, and a
//! service running on its own tokio runtime (so a "crash" can be simulated by
//! dropping that runtime without a clean shutdown).

#![allow(dead_code)]
#![allow(clippy::unwrap_used)]

use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use honeypot_core::{ExecutionId, HarnessKind};
use honeypot_engine::HarnessRegistry;
use honeypot_harness::fake::{FakeHarness, FakeScript};
use honeypot_service::{HarnessSetup, Service, ServiceConfig, SnapshotPolicy};
use honeypot_store::{DataLayout, TaskLayout};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

pub mod phones;
pub mod puppet;

/// The longest wait for something to happen. Only a failure lasts that long: on a loaded machine
/// a run that goes well was seen to take more than 90 seconds, Git alone 20 between two steps.
pub const TIMEOUT: Duration = Duration::from_secs(240);
pub const PROJECT: &str = "demo";
pub const ORCHESTRATION: &str = "fake-flow";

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

pub fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=HoneyPot Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        // No housekeeping behind our back: its files vanish while a template is copied.
        .args(["-c", "maintenance.auto=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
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

/// Folders of one test: the root folder, the data folder and the git repository.
pub struct Env {
    pub tmp: TempDir,
    pub root: PathBuf,
    pub repo: PathBuf,
    pub layout: DataLayout,
}

pub fn copy_template_repo(repo: &Path) {
    static TEMPLATE: std::sync::OnceLock<TempDir> = std::sync::OnceLock::new();
    let tpl = TEMPLATE
        .get_or_init(|| {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().join("repo");
            std::fs::create_dir_all(&dir).unwrap();
            git(&dir, &["init", "-q", "-b", "main"]);
            // The agents and the service commit there as the human: a new machine has no identity.
            let cfg = dir.join(".git/config");
            let mut text = std::fs::read_to_string(&cfg).unwrap();
            text.push_str("\n[user]\n\tname = HoneyPot Test\n\temail = test@example.com\n");
            std::fs::write(&cfg, text).unwrap();
            std::fs::write(dir.join("README.md"), "demo\n").unwrap();
            git(&dir, &["add", "-A"]);
            git(&dir, &["commit", "-q", "-m", "initial"]);
            tmp
        })
        .path()
        .join("repo");
    copy_dir(&tpl, repo);
}

impl Env {
    pub fn new() -> Self {
        Self::build(true)
    }

    /// Like [`Env::new`], with no repository declared on the demo project: runs skip
    /// git worktrees and checkpoints (for tests that do not exercise git).
    pub fn no_repo() -> Self {
        Self::build(false)
    }

    fn build(with_repo: bool) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        if with_repo {
            copy_template_repo(&repo);
        }

        let root = tmp.path().join("root");
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/root");
        copy_dir(&example, &root);
        std::fs::write(root.join("agents/fake-analyst.yaml"), FAKE_AGENT).unwrap();
        std::fs::write(root.join("orchestrations/fake-flow.yaml"), FAKE_FLOW).unwrap();
        let project_yaml = if with_repo {
            let repo_path = repo.display().to_string().replace('\\', "/");
            format!("name: Demo\nrepos:\n  - name: app\n    path: '{repo_path}'\n")
        } else {
            "name: Demo\nrepos: []\n".to_owned()
        };
        std::fs::write(
            root.join("projects").join(PROJECT).join("project.yaml"),
            project_yaml,
        )
        .unwrap();

        let layout = DataLayout::new(tmp.path().join("data"));
        Self {
            tmp,
            root,
            repo,
            layout,
        }
    }

    pub fn config(&self) -> ServiceConfig {
        self.config_with_script(FAKE_SCRIPT)
    }

    /// [`Env::config`] with another fake scenario (every session plays it).
    pub fn config_with_script(&self, yaml: &str) -> ServiceConfig {
        let mut registry = HarnessRegistry::new();
        let script = FakeScript::from_yaml(yaml).unwrap();
        registry.register_bridged(HarnessKind::Fake, Arc::new(FakeHarness::new(script)));
        let mut config = ServiceConfig::new(self.layout.clone(), &self.root);
        config.addr = SocketAddr::from(([127, 0, 0, 1], 0));
        config.harnesses = HarnessSetup::Custom(registry);
        config.watch_root = false;
        config.mobile = phones::Outside::default().setup();
        // Never the sign-ins of the machine that runs the tests.
        config.sign_in.logins.clear();
        config.snapshots = SnapshotPolicy {
            every: 200,
            keep: 3,
        };
        config
    }

    pub fn start(&self) -> Running {
        Running::start(self.config())
    }

    /// The folder of a task (its name ends with the end of the id).
    pub fn task_folder(&self, task: &str) -> TaskLayout {
        self.folder(|f| f.name().ends_with(&task[task.len() - 8..]))
    }

    /// The folder of the task an execution belongs to.
    pub fn folder_of(&self, execution: &str) -> TaskLayout {
        self.folder(|f| f.run_dir(&execution.into()).is_dir())
    }

    fn folder(&self, wanted: impl Fn(&TaskLayout) -> bool) -> TaskLayout {
        let folders = self.layout.task_folders().unwrap();
        folders.into_iter().find(wanted).expect("the task folder")
    }

    /// The worktree of an execution in the demo repository.
    pub fn worktree_of(&self, execution: &str) -> PathBuf {
        let name = TaskLayout::run_worktree_name(&ExecutionId::from(execution));
        self.folder_of(execution).worktree(&name).join("app")
    }

    pub fn branch_of(&self, execution: &str) -> String {
        let name = TaskLayout::run_worktree_name(&ExecutionId::from(execution));
        format!("hp/{}/{name}", self.folder_of(execution).name())
    }
}

enum Stop {
    Graceful,
    Crash,
}

/// A service on its own thread and runtime.
pub struct Running {
    pub addr: SocketAddr,
    pub token: String,
    http: reqwest::Client,
    stop: UnboundedSender<Stop>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    pub fn start(config: ServiceConfig) -> Self {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (stop_tx, mut stop_rx) = unbounded_channel();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .enable_all()
                .build()
                .unwrap();
            let service = rt.block_on(Service::start(config)).unwrap();
            ready_tx
                .send((service.addr, service.token.clone()))
                .unwrap();
            let mut asked = service.core.subscribe_shutdown();
            let stop = rt.block_on(async {
                tokio::select! {
                    stop = stop_rx.recv() => stop,
                    // `POST /shutdown`: whoever runs the service then stops it.
                    _ = asked.wait_for(|asked| *asked) => Some(Stop::Graceful),
                }
            });
            match stop {
                Some(Stop::Graceful) => rt.block_on(service.shutdown()).unwrap(),
                // Simulated crash: nothing is flushed, the runtime just disappears.
                Some(Stop::Crash) | None => drop(service),
            }
            drop(rt);
        });
        let (addr, token) = ready_rx.recv_timeout(TIMEOUT).expect("service starts");
        Self {
            addr,
            token,
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            stop: stop_tx,
            thread: Some(thread),
        }
    }

    /// Clean stop: snapshots are written.
    pub fn shutdown(mut self) {
        let _ = self.stop.send(Stop::Graceful);
        self.thread.take().unwrap().join().unwrap();
    }

    /// Dies without a clean shutdown (the service process was killed).
    pub fn crash(mut self) {
        let _ = self.stop.send(Stop::Crash);
        self.thread.take().unwrap().join().unwrap();
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}/api/v1{path}", self.addr)
    }

    pub async fn call(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .http
            .request(method, self.url(path))
            .bearer_auth(&self.token);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        let value = serde_json::from_str(&text).unwrap_or(Value::String(text));
        (status, value)
    }

    pub async fn get(&self, path: &str) -> Value {
        let (status, value) = self.call(Method::GET, path, None).await;
        assert!(status.is_success(), "GET {path}: {status} {value}");
        value
    }

    pub async fn post(&self, path: &str, body: Value) -> Value {
        let (status, value) = self.call(Method::POST, path, Some(body)).await;
        assert!(status.is_success(), "POST {path}: {status} {value}");
        value
    }

    /// Adds the demo project and creates a task; returns the task id.
    pub async fn new_task(&self, title: &str) -> String {
        let (status, _) = self
            .call(Method::POST, "/projects", Some(json!({ "id": PROJECT })))
            .await;
        assert!(status.is_success());
        let task = self
            .post(
                &format!("/projects/{PROJECT}/tasks"),
                json!({
                    "title": title,
                    "description": "Print hello on start.",
                    "success_criteria": ["the greeting is printed"],
                    "ticket_url": "https://github.com/example/repo/issues/1",
                }),
            )
            .await;
        task["id"].as_str().unwrap().to_owned()
    }

    /// Starts the fake orchestration on a task; returns the execution id.
    pub async fn run(&self, task: &str) -> String {
        let execution = self
            .post(
                &format!("/projects/{PROJECT}/tasks/{task}/executions"),
                json!({ "orchestration": ORCHESTRATION, "mode": "worktree" }),
            )
            .await;
        execution["id"].as_str().unwrap().to_owned()
    }

    /// Waits until the inbox holds a request; returns it.
    pub async fn wait_for_inbox(&self) -> Value {
        wait_for("an inbox item", || async {
            let inbox = self.get("/inbox").await;
            inbox["items"].as_array().and_then(|i| i.first().cloned())
        })
        .await
    }

    /// The user approves the finished work, then closes the task.
    pub async fn approve_and_close(&self, task: &str, execution: &str) {
        let request = self.wait_for_inbox().await["request"].clone();
        let request = request.as_str().unwrap();
        let approve = json!({ "kind": "approve" });
        self.post(&format!("/inbox/{request}/answer"), approve)
            .await;
        self.wait_for_status(execution, "succeeded").await;
        self.post(&format!("/tasks/{task}/close"), json!({})).await;
    }

    pub async fn wait_for_status(&self, execution: &str, status: &str) -> Value {
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        loop {
            let view = self.get(&format!("/executions/{execution}")).await;
            if view["status"] == status {
                return view;
            }
            if tokio::time::Instant::now() >= deadline {
                let events = self.get(&format!("/executions/{execution}/events")).await;
                panic!("timed out waiting for {status}: {view:#}\n{events:#}");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // A test that panicked leaves the service running: stop it anyway.
        if let Some(thread) = self.thread.take() {
            let _ = self.stop.send(Stop::Crash);
            let _ = thread.join();
        }
    }
}

/// Polls until `probe` returns something, or fails after [`TIMEOUT`].
pub async fn wait_for<T, F, Fut>(what: &str, mut probe: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let deadline = tokio::time::Instant::now() + TIMEOUT;
    loop {
        if let Some(found) = probe().await {
            return found;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
