//! Test support: a configuration root on disk, a temporary git repository, and a
//! fake harness that plays one scripted scenario per agent name.

#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use honeypot_config::ResolvedOrchestration;
use honeypot_core::models::{HarnessModels, ModelInfo};
use honeypot_core::{
    EventEnvelope, ExecutionEvent, ExecutionId, ExecutionState, ExecutionStatus, HarnessKind,
    HumanRequestKind, ProjectId, Projection, RequestId, SessionControls, SlashCommand,
};
use honeypot_engine::{
    ENV_AGENT, Engine, EngineConfig, EngineEvent, ExecutionHandle, FakeGitHost, HarnessRegistry,
    StartRequest, TaskSpec, WorkspaceMode,
};
use honeypot_harness::fake::{FakeHarness, FakeScript};
use honeypot_harness::models::ListError;
use honeypot_harness::{
    Harness, HarnessError, HarnessEvent, HarnessSession, LiveSettings, MidTurn, PermissionDecision,
    SessionSpec, UserMessage,
};
use honeypot_store::{DataLayout, TaskLayout};
use tempfile::TempDir;
use tokio::sync::broadcast;

/// Only there to catch a hang: starting Git alone takes 0.4 s on some Windows machines, and a loaded one is slower still.
pub const TIMEOUT: Duration = Duration::from_secs(90);

// ---------------------------------------------------------------------------
// Router harness
// ---------------------------------------------------------------------------

/// One session started by the router.
#[derive(Debug, Clone)]
pub struct SessionRecord {
    pub agent: String,
    pub env: BTreeMap<String, String>,
    pub additional_dirs: Vec<PathBuf>,
    pub prompts: Vec<String>,
    /// Every message sent, images included (`prompts` keeps their text).
    pub messages: Vec<UserMessage>,
    /// The full spec the session was started with.
    pub spec: SessionSpec,
    /// Settings changed while it ran.
    pub configured: Vec<LiveSettings>,
    /// Full access requested for the Codex session.
    pub codex_access: Vec<bool>,
}

#[derive(Default)]
struct RouterState {
    /// Scripts by agent name; the last one is replayed forever.
    scripts: HashMap<String, VecDeque<FakeScript>>,
    sessions: Vec<Arc<Mutex<SessionRecord>>>,
    /// What the commands were asked with.
    asked: Vec<SessionSpec>,
}

/// Harness that picks the fake scenario from the agent name (`HONEYPOT_AGENT`).
#[derive(Clone)]
pub struct Router {
    kind: HarnessKind,
    state: Arc<Mutex<RouterState>>,
}

impl Router {
    pub fn new(kind: HarnessKind) -> Self {
        Self {
            kind,
            state: Arc::default(),
        }
    }

    /// Same scenarios, another harness kind.
    pub fn with_kind(&self, kind: HarnessKind) -> Self {
        Self {
            kind,
            state: Arc::clone(&self.state),
        }
    }

    /// Queues a scenario (YAML of `FakeScript`) for `agent`.
    pub fn script(&self, agent: &str, yaml: &str) -> &Self {
        let script = FakeScript::from_yaml(yaml).expect("valid fake script");
        self.state
            .lock()
            .unwrap()
            .scripts
            .entry(agent.to_owned())
            .or_default()
            .push_back(script);
        self
    }

    pub fn sessions(&self) -> Vec<SessionRecord> {
        self.state
            .lock()
            .unwrap()
            .sessions
            .iter()
            .map(|s| s.lock().unwrap().clone())
            .collect()
    }

    /// The questions about the commands, in order.
    pub fn asked(&self) -> Vec<SessionSpec> {
        self.state.lock().unwrap().asked.clone()
    }

    pub fn sessions_of(&self, agent: &str) -> Vec<SessionRecord> {
        self.sessions()
            .into_iter()
            .filter(|s| s.agent == agent)
            .collect()
    }
}

#[async_trait]
impl Harness for Router {
    fn kind(&self) -> HarnessKind {
        self.kind
    }

    fn controls(&self) -> SessionControls {
        SessionControls::ALL
    }

    /// Never what the machine of the test has.
    fn is_installed(&self) -> bool {
        self.kind != HarnessKind::Pi
    }

    async fn models(&self) -> Result<HarnessModels, ListError> {
        let model = ModelInfo {
            id: format!("{}-large", self.kind),
            name: "Large".into(),
            full_id: None,
            efforts: Some(vec!["low".into(), "high".into()]),
        };
        Ok(HarnessModels {
            default: Some(model.clone()),
            models: vec![model],
        })
    }

    async fn commands(&self, spec: SessionSpec) -> Result<Vec<SlashCommand>, HarnessError> {
        let agent = spec.env.get(ENV_AGENT).cloned().unwrap_or_default();
        let mut state = self.state.lock().unwrap();
        let commands = state
            .scripts
            .get(&agent)
            .and_then(|s| s.front())
            .map(|s| s.commands.clone());
        state.asked.push(spec);
        Ok(commands.unwrap_or_default())
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let agent = spec.env.get(ENV_AGENT).cloned().unwrap_or_default();
        let (script, record) = {
            let mut state = self.state.lock().unwrap();
            let queue = state.scripts.entry(agent.clone()).or_default();
            let script = if queue.len() > 1 {
                queue.pop_front()
            } else {
                queue.front().cloned()
            }
            .ok_or_else(|| HarnessError::Script(format!("no script for agent {agent:?}")))?;
            let record = Arc::new(Mutex::new(SessionRecord {
                agent,
                env: spec.env.clone(),
                additional_dirs: spec.additional_dirs.clone(),
                prompts: Vec::new(),
                messages: Vec::new(),
                spec: spec.clone(),
                configured: Vec::new(),
                codex_access: Vec::new(),
            }));
            state.sessions.push(Arc::clone(&record));
            (script, record)
        };
        let inner = FakeHarness::new(script).start(spec).await?;
        Ok(Box::new(Recording { inner, record }))
    }
}

struct Recording {
    inner: Box<dyn HarnessSession>,
    record: Arc<Mutex<SessionRecord>>,
}

#[async_trait]
impl HarnessSession for Recording {
    fn session_id(&self) -> Option<&str> {
        self.inner.session_id()
    }

    fn mid_turn(&self) -> MidTurn {
        self.inner.mid_turn()
    }

    fn accepts_images(&self) -> bool {
        self.inner.accepts_images()
    }

    async fn send(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        {
            let mut record = self.record.lock().unwrap();
            record.prompts.push(message.text.clone());
            record.messages.push(message.clone());
        }
        self.inner.send(message).await
    }

    async fn next_event(&mut self) -> Option<HarnessEvent> {
        self.inner.next_event().await
    }

    async fn reply_suggestion(&mut self) -> Option<String> {
        self.inner.reply_suggestion().await
    }

    async fn answer_permission(
        &mut self,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<(), HarnessError> {
        self.inner.answer_permission(request_id, decision).await
    }

    fn unread(&self) -> usize {
        self.inner.unread()
    }

    async fn interrupt(&mut self) -> Result<(), HarnessError> {
        self.inner.interrupt().await
    }

    async fn configure(&mut self, settings: LiveSettings) -> Result<(), HarnessError> {
        self.inner.configure(settings.clone()).await?;
        self.record.lock().unwrap().configured.push(settings);
        Ok(())
    }

    fn set_codex_full_access(&mut self, full: bool) {
        self.record.lock().unwrap().codex_access.push(full);
    }

    async fn stop(&mut self) -> Result<(), HarnessError> {
        self.inner.stop().await
    }
}

// ---------------------------------------------------------------------------
// Git repository
// ---------------------------------------------------------------------------

pub fn git(dir: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn init_repo(dir: &Path) {
    static TEMPLATE: std::sync::OnceLock<TempDir> = std::sync::OnceLock::new();
    let tpl = TEMPLATE
        .get_or_init(|| {
            let tmp = tempfile::tempdir().unwrap();
            let repo = tmp.path().join("repo");
            std::fs::create_dir_all(&repo).unwrap();
            git(&repo, &["init", "-q", "-b", "main"]);
            // The engine commits there with the identity of the human: a new machine has none.
            let cfg = repo.join(".git/config");
            let mut text = std::fs::read_to_string(&cfg).unwrap();
            text.push_str("\n[user]\n\tname = HoneyPot Test\n\temail = test@example.com\n");
            std::fs::write(&cfg, text).unwrap();
            std::fs::write(repo.join("README.md"), "demo\n").unwrap();
            git(&repo, &["add", "-A"]);
            git(&repo, &["commit", "-q", "-m", "initial"]);
            tmp
        })
        .path()
        .join("repo");
    copy_dir(&tpl, dir);
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

// ---------------------------------------------------------------------------
// Fixture
// ---------------------------------------------------------------------------

pub struct Fixture {
    pub tmp: TempDir,
    pub repo: PathBuf,
    pub config_root: PathBuf,
    pub layout: DataLayout,
    pub router: Router,
    pub git_host: Arc<FakeGitHost>,
    pub engine: Engine,
}

pub const PROJECT: &str = "demo";

impl Fixture {
    /// `agents`: (name, extra YAML lines, e.g. `"fallback: dev-codex"`), harness `fake`
    /// unless the extra lines say otherwise.
    pub fn new(
        agents: &[(&str, &str)],
        orchestrations: &[(&str, &str)],
        total_slots: Option<usize>,
    ) -> Self {
        Self::new_in("data", agents, orchestrations, total_slots)
    }

    /// Like [`Fixture::new`], with no repository declared on the demo project: runs skip
    /// git worktrees and checkpoints (for tests of orchestration, mail, permissions, etc.).
    pub fn no_repos(
        agents: &[(&str, &str)],
        orchestrations: &[(&str, &str)],
        total_slots: Option<usize>,
    ) -> Self {
        Self::custom_opts(
            "data",
            false,
            agents,
            orchestrations,
            |layout, router, git_host| {
                let mut harnesses = HarnessRegistry::new();
                harnesses.register_bridged(HarnessKind::Fake, Arc::new(router.clone()));
                for kind in [
                    HarnessKind::Codex,
                    HarnessKind::Antigravity,
                    HarnessKind::Pi,
                ] {
                    harnesses.register_bridged(kind, Arc::new(router.with_kind(kind)));
                }
                let mut limits = honeypot_engine::scheduler::SchedulerLimits::default();
                if let Some(total) = total_slots {
                    limits = limits.with_total(total);
                }
                let config = EngineConfig::new(layout, harnesses)
                    .with_scheduler(honeypot_engine::scheduler::SchedulerHandle::new(limits))
                    .with_git_host(git_host);
                Engine::new(config)
            },
        )
    }

    /// [`Fixture::new`] with the data folder at `data` (relative to the temporary folder).
    pub fn new_in(
        data: &str,
        agents: &[(&str, &str)],
        orchestrations: &[(&str, &str)],
        total_slots: Option<usize>,
    ) -> Self {
        Self::custom_in(data, agents, orchestrations, |layout, router, git_host| {
            let mut harnesses = HarnessRegistry::new();
            harnesses.register_bridged(HarnessKind::Fake, Arc::new(router.clone()));
            for kind in [
                HarnessKind::Codex,
                HarnessKind::Antigravity,
                HarnessKind::Pi,
            ] {
                harnesses.register_bridged(kind, Arc::new(router.with_kind(kind)));
            }
            let mut limits = honeypot_engine::scheduler::SchedulerLimits::default();
            if let Some(total) = total_slots {
                limits = limits.with_total(total);
            }
            let config = EngineConfig::new(layout, harnesses)
                .with_scheduler(honeypot_engine::scheduler::SchedulerHandle::new(limits))
                .with_git_host(git_host);
            Engine::new(config)
        })
    }

    /// Another service opens the same folder.
    pub fn engine_again(&self) -> Engine {
        let mut harnesses = HarnessRegistry::new();
        harnesses.register_bridged(HarnessKind::Fake, Arc::new(self.router.clone()));
        Engine::new(EngineConfig::new(self.layout.clone(), harnesses))
    }

    /// Same configuration root, with the engine built by `build` (harnesses,
    /// limits, MCP server…).
    pub fn custom(
        agents: &[(&str, &str)],
        orchestrations: &[(&str, &str)],
        build: impl FnOnce(DataLayout, &Router, Arc<FakeGitHost>) -> Engine,
    ) -> Self {
        Self::custom_in("data", agents, orchestrations, build)
    }

    pub fn custom_no_repos(
        agents: &[(&str, &str)],
        orchestrations: &[(&str, &str)],
        build: impl FnOnce(DataLayout, &Router, Arc<FakeGitHost>) -> Engine,
    ) -> Self {
        Self::custom_opts("data", false, agents, orchestrations, build)
    }

    pub fn custom_in(
        data: &str,
        agents: &[(&str, &str)],
        orchestrations: &[(&str, &str)],
        build: impl FnOnce(DataLayout, &Router, Arc<FakeGitHost>) -> Engine,
    ) -> Self {
        Self::custom_opts(data, true, agents, orchestrations, build)
    }

    fn custom_opts(
        data: &str,
        with_repo: bool,
        agents: &[(&str, &str)],
        orchestrations: &[(&str, &str)],
        build: impl FnOnce(DataLayout, &Router, Arc<FakeGitHost>) -> Engine,
    ) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        if with_repo {
            init_repo(&repo);
        }
        let config_root = tmp.path().join("config");
        std::fs::create_dir_all(config_root.join("agents")).unwrap();
        std::fs::create_dir_all(config_root.join("orchestrations")).unwrap();
        std::fs::create_dir_all(config_root.join("projects").join(PROJECT)).unwrap();
        for (name, extra) in agents {
            let harness = if extra.contains("harness:") {
                String::new()
            } else {
                "harness: fake\n".to_owned()
            };
            std::fs::write(
                config_root.join("agents").join(format!("{name}.yaml")),
                format!("name: {name}\n{harness}instructions: You are {name}.\n{extra}\n"),
            )
            .unwrap();
        }
        for (name, yaml) in orchestrations {
            std::fs::write(
                config_root
                    .join("orchestrations")
                    .join(format!("{name}.yaml")),
                yaml,
            )
            .unwrap();
        }
        let project_yaml = if with_repo {
            let repo_path = repo.display().to_string().replace('\\', "/");
            format!(
                "name: Demo\nrepos:\n  - name: app\n    path: '{repo_path}'\n    checks:\n      status: git status --short\n"
            )
        } else {
            "name: Demo\nrepos: []\n".to_owned()
        };
        std::fs::write(
            config_root
                .join("projects")
                .join(PROJECT)
                .join("project.yaml"),
            project_yaml,
        )
        .unwrap();

        let layout = DataLayout::new(tmp.path().join(data));
        let router = Router::new(HarnessKind::Fake);
        let git_host = Arc::new(FakeGitHost::new());
        let engine = build(layout.clone(), &router, git_host.clone());
        Self {
            tmp,
            repo,
            config_root,
            layout,
            router,
            git_host,
            engine,
        }
    }

    pub fn resolve(&self, orchestration: &str) -> ResolvedOrchestration {
        let catalog = honeypot_config::load_root(&self.config_root);
        honeypot_config::resolve(&catalog, PROJECT, orchestration)
            .unwrap_or_else(|e| panic!("cannot resolve {orchestration}: {e:?}"))
    }

    pub fn start(&self, orchestration: &str, mode: WorkspaceMode) -> ExecutionHandle {
        self.try_start(orchestration, mode)
            .expect("execution starts")
    }

    pub fn try_start(
        &self,
        orchestration: &str,
        mode: WorkspaceMode,
    ) -> Result<ExecutionHandle, honeypot_engine::EngineError> {
        let task = TaskSpec::new("Add a greeting")
            .with_description("Print hello on start.")
            .with_criteria(["The greeting is printed"]);
        let folder = self.task_folder(&task);
        self.engine.start(StartRequest {
            folder,
            task,
            resolved: self.resolve(orchestration),
            mode,
            repos: None,
            start_from: Vec::new(),
            commits: Default::default(),
        })
    }

    pub fn project(&self) -> ProjectId {
        ProjectId::from(PROJECT)
    }

    /// The folder of `task`, as the service names it.
    pub fn task_folder(&self, task: &TaskSpec) -> TaskLayout {
        self.layout.new_task(&task.id, &task.title)
    }

    /// The folder of the task that `execution` runs in.
    pub fn folder_of(&self, execution: &ExecutionId) -> TaskLayout {
        std::fs::read_dir(self.layout.tasks_dir())
            .unwrap()
            .map(|entry| TaskLayout::at(entry.unwrap().path()))
            .find(|folder| folder.run_dir(execution).is_dir())
            .expect("a task folder holds the execution")
    }

    pub fn artifacts_dir(&self, execution: &ExecutionId) -> PathBuf {
        self.folder_of(execution).run_artifacts(execution)
    }

    pub fn attachments_dir(&self, execution: &ExecutionId) -> PathBuf {
        self.folder_of(execution).run_attachments(execution)
    }

    pub fn execution_dir(&self, execution: &ExecutionId) -> PathBuf {
        self.folder_of(execution).run_dir(execution)
    }

    /// The worktree of the fixture's repository (`app`) for `execution`.
    pub fn worktree(&self, execution: &ExecutionId) -> PathBuf {
        self.folder_of(execution)
            .worktree(&TaskLayout::run_worktree_name(execution))
            .join("app")
    }

    pub fn journal_path(&self, execution: &ExecutionId) -> PathBuf {
        self.folder_of(execution).run_events(execution)
    }

    /// Read only: `EventLog::open` would cut a line the engine is writing.
    pub fn journal(&self, execution: &ExecutionId) -> Vec<EventEnvelope<ExecutionEvent>> {
        honeypot_store::read_from(self.journal_path(execution), 1).unwrap()
    }

    pub fn replay(&self, execution: &ExecutionId) -> ExecutionState {
        ExecutionState::replay(&self.journal(execution))
    }
}

// ---------------------------------------------------------------------------
// Waiting on events
// ---------------------------------------------------------------------------

/// Next `HumanRequested` of `execution`.
pub async fn next_human(
    rx: &mut broadcast::Receiver<EngineEvent>,
    execution: &ExecutionId,
) -> (RequestId, HumanRequestKind, String) {
    next_journal(rx, execution, |event| match event {
        ExecutionEvent::HumanRequested {
            request,
            kind,
            step,
            ..
        } => Some((request.clone(), *kind, step.to_string())),
        _ => None,
    })
    .await
}

/// Waits for the first journaled event of `execution` that `pick` accepts.
pub async fn next_journal<T>(
    rx: &mut broadcast::Receiver<EngineEvent>,
    execution: &ExecutionId,
    mut pick: impl FnMut(&ExecutionEvent) -> Option<T>,
) -> T {
    tokio::time::timeout(TIMEOUT, async {
        loop {
            match rx.recv().await {
                Ok(EngineEvent::Journal {
                    execution: e,
                    envelope,
                }) if &e == execution => {
                    if let Some(found) = pick(&envelope.event) {
                        return found;
                    }
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => panic!("event channel closed"),
            }
        }
    })
    .await
    .expect("expected event in time")
}

/// Waits for the end of the execution; returns the engine's final state.
pub async fn finish(handle: ExecutionHandle) -> ExecutionState {
    let (_, state) = tokio::time::timeout(TIMEOUT, handle.finish())
        .await
        .expect("execution ends in time");
    state
}

/// Steps of the final state, as `(step, state)`.
pub fn step_states(state: &ExecutionState) -> BTreeMap<String, honeypot_core::StepState> {
    state
        .steps
        .iter()
        .map(|(k, v)| (k.to_string(), v.state))
        .collect()
}

pub fn assert_finished(state: &ExecutionState, status: ExecutionStatus) {
    assert_eq!(state.lifecycle, status, "reason: {:?}", state.status_reason);
}
