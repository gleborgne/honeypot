//! The HTTP client against the real service, started in-process on a temporary data folder and a
//! free port, with the fake harness only (never a real LLM).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use honeypot_core::{ExecutionStatus, HarnessKind, ProjectId, TaskId};
use honeypot_engine::HarnessRegistry;
use honeypot_harness::fake::{FakeHarness, FakeScript};
use honeypot_service::{HarnessSetup, Service, ServiceConfig};
use honeypot_store::DataLayout;

use honeypot_client::board::{BoardClient, NewTask, TaskChange};
use honeypot_client::http::{HttpClient, ServiceAddress};
use honeypot_client::*;

#[path = "service/plan_gate.rs"]
mod plan_gate;
#[path = "service/points.rs"]
mod points;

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
        // No housekeeping behind our back: its files vanish while a template is copied.
        .args(["-c", "maintenance.auto=false"])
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
    static TEMPLATE: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let tpl = TEMPLATE
        .get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            let repo = dir.path().join("repo");
            std::fs::create_dir_all(&repo).unwrap();
            git(&repo, &["init", "-q", "-b", "main"]);
            std::fs::write(repo.join("README.md"), "demo\n").unwrap();
            git(&repo, &["add", "-A"]);
            git(&repo, &["commit", "-q", "-m", "initial"]);
            dir
        })
        .path()
        .join("repo");
    let repo = tmp.join("repo");
    copy_dir(&tpl, &repo);

    let root = tmp.join("root");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/root"),
        &root,
    );
    std::fs::write(root.join("agents/fake-analyst.yaml"), FAKE_AGENT).unwrap();
    std::fs::write(root.join("orchestrations/fake-flow.yaml"), FAKE_FLOW).unwrap();
    let repo_path = repo.display().to_string().replace('\\', "/");
    std::fs::write(
        root.join("projects").join(PROJECT).join("project.yaml"),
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
        Self::playing(FAKE_SCRIPT, root, layout)
    }

    /// Its agents do what `script` says.
    fn playing(script: &str, root: &Path, layout: DataLayout) -> Self {
        let mut registry = HarnessRegistry::new();
        let script = FakeScript::from_yaml(script).unwrap();
        registry.register_bridged(HarnessKind::Fake, Arc::new(FakeHarness::new(script)));
        let mut config = ServiceConfig::new(layout, root);
        config.addr = SocketAddr::from(([127, 0, 0, 1], 0));
        config.harnesses = HarnessSetup::Custom(registry);
        config.watch_root = false;
        // Never the sign-ins of the machine that runs the tests.
        config.sign_in.logins.clear();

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

/// A task of `project`, not started.
fn new_task(client: &HttpClient, project: &ProjectId, title: &str, description: &str) -> TaskId {
    client
        .add_task(NewTask {
            title: title.into(),
            description: description.into(),
            links: vec![project.clone()].into(),
            ticket_url: None,
        })
        .unwrap()
}

fn fake_flow() -> LaunchOptions {
    LaunchOptions {
        orchestration: "fake-flow".into(),
        points: vec![],
        mode: WorkMode::Worktree,
        repos: Vec::new(),
        engine: None,
        end: None,
        code: Vec::new(),
        agent_review: None,
        chat: None,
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
    let addable = client.addable_projects().unwrap();
    assert_eq!(addable, [ProjectId::from(PROJECT)]);
    client.add_project(&addable[0]).unwrap();
    assert!(client.addable_projects().unwrap().is_empty());
    let projects = client.projects().unwrap();
    assert_eq!(projects.len(), 1, "{projects:?}");
    assert_eq!(projects[0].id.as_str(), PROJECT);
    assert_eq!(projects[0].repos, ["app"]);

    // Removing a project only drops it from the list; it can be added again.
    client.remove_project(&addable[0]).unwrap();
    assert!(client.projects().unwrap().is_empty());
    assert_eq!(client.addable_projects().unwrap(), addable);
    assert!(client.remove_project(&addable[0]).is_err());
    client.add_project(&addable[0]).unwrap();
    let projects = client.projects().unwrap();

    // The agents of the catalog, then a file edited by hand and reloaded.
    let agents = client.agents(Some(&projects[0].id)).unwrap();
    let analyst = agents.iter().find(|a| a.name == "fake-analyst").unwrap();
    assert_eq!(analyst.scope, Scope::Global);
    assert!(
        analyst.file.ends_with("fake-analyst.yaml"),
        "{}",
        analyst.file
    );
    assert!(analyst.diagnostics.is_empty());
    std::fs::write(
        &analyst.file,
        format!("{FAKE_AGENT}skills: [missing-skill]\n"),
    )
    .unwrap();
    client.reload_catalog().unwrap();
    let reloaded = client.agents(None).unwrap();
    let analyst = reloaded.iter().find(|a| a.name == "fake-analyst").unwrap();
    assert_eq!(analyst.skills, ["missing-skill"]);
    std::fs::write(&analyst.file, FAKE_AGENT).unwrap();
    client.reload_catalog().unwrap();

    // A task created through the client shows on the board and as a live event.
    let task = new_task(
        &client,
        &projects[0].id,
        "Say hello",
        "Print hello on start.",
    );
    client.start_execution(&task, fake_flow()).unwrap();
    // A scoped update is also a reason to refresh this task, but never
    // accept a notification about a different task.
    let changed = |e: &ServiceEvent| {
        *e == ServiceEvent::Changed
            || matches!(e, ServiceEvent::Touched(change) if change.task.as_ref() == Some(&task))
    };
    wait_event(&events, changed);
    let cards = client.kanban().unwrap();
    assert!(cards.iter().any(|c| c.id == task), "{cards:?}");

    // Editing a task goes through `PATCH`; the form reads the new fields back.
    let fields = client.task_fields(&task).unwrap();
    assert_eq!(fields.description, "Print hello on start.");
    client
        .change_task(
            &task,
            TaskChange {
                title: Some("Say hello twice".into()),
                description: Some("Print hello, twice.".into()),
                criteria: Some(vec!["two greetings".into(), "no crash".into()]),
            },
        )
        .unwrap();
    let fields = client.task_fields(&task).unwrap();
    assert_eq!(fields.title, "Say hello twice");
    assert_eq!(fields.description, "Print hello, twice.");
    assert_eq!(fields.criteria, ["two greetings", "no crash"]);

    // The fake flow stops at its review gate: the decision reaches the inbox.
    let deadline = Instant::now() + TIMEOUT;
    let decision = loop {
        if let Some(found) = client.inbox().unwrap().into_iter().next() {
            break found;
        }
        assert!(Instant::now() < deadline, "no inbox item");
        wait_event(&events, changed);
    };
    assert_eq!(decision.task, task);
    let view = client.execution(&task).unwrap().expect("an execution");
    assert_eq!(view.steps.len(), 2);
    assert!(!client.log(&view.id).unwrap().is_empty());

    // Where it works, and where it can go back to.
    assert_eq!(view.mode, WorkMode::Worktree);
    assert_eq!(view.repos, ["app"]);
    assert!(
        view.branch.as_deref().is_some_and(|b| b.starts_with("hp/")),
        "{view:?}"
    );
    assert_eq!(
        view.checkpoints.first().map(|c| c.id.as_str()),
        Some("spec")
    );
    assert!(client.counters().is_ok());

    // "Pause the task" from the inbox, then resume from the cockpit.
    client
        .answer(&decision.id, Answer::PauseTask.into())
        .unwrap();
    let status = |client: &HttpClient| client.execution(&task).unwrap().unwrap().status;
    assert_eq!(status(&client), ExecutionStatus::Paused);
    client.control(&view.id, ControlAction::Resume).unwrap();
    assert_eq!(status(&client), ExecutionStatus::WaitingReview);

    // Going back before the agent step: it runs again and the gate asks again.
    client.rewind(&view.id, "spec", false).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if client.inbox().unwrap().iter().any(|d| d.id != decision.id) {
            break;
        }
        assert!(Instant::now() < deadline, "no new review after going back");
        std::thread::sleep(Duration::from_millis(100));
    }

    // A task that waits, and a launch at a given time.
    let project = &projects[0].id;
    new_task(&client, project, "First", "");
    let later = new_task(&client, project, "Later", "");
    client
        .schedule_task(&later, "2099-01-01 08:00", fake_flow())
        .unwrap();
    assert_eq!(
        client.schedule_task(&later, "someday", fake_flow()),
        Err(ClientError::BadDate("someday".into()))
    );
    let cards = client.kanban().unwrap();
    let planned = cards.iter().find(|c| c.id == later).unwrap();
    assert!(
        planned
            .badges
            .iter()
            .any(|b| matches!(b, Badge::Scheduled(_))),
        "{planned:?}"
    );

    drop(events);
    drop(client);
    drop(service);
}

/// The agent of the free chats of the root folder (§9), on the fake harness.
const CHAT_AGENT: &str = "name: chat\nharness: fake\ninstructions: You answer questions.\n";

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 1, 2, 3];

/// Waits until `check` gives something, polling the service.
fn poll<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn opens_agents_and_free_chats_of_the_real_service() {
    let tmp = tempfile::tempdir().unwrap();
    let (root, layout) = prepare(tmp.path());
    std::fs::write(root.join("agents/chat.yaml"), CHAT_AGENT).unwrap();
    let service = Running::start(&root, layout.clone());
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://{}", service.addr),
        token: None,
        token_file: Some(layout.api_token_file()),
    });
    let project = ProjectId::from(PROJECT);
    client.add_project(&project).unwrap();

    // The agent of a task: its session, then its transcript once it is done.
    let task = new_task(&client, &project, "Say hello", "Print hello on start.");
    client.start_execution(&task, fake_flow()).unwrap();
    poll("the review gate", || {
        client.inbox().unwrap().into_iter().next()
    });
    let execution = client.execution(&task).unwrap().expect("an execution").id;
    let sessions = client.sessions(&execution).unwrap();
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    let session = &sessions[0];
    assert_eq!(session.name, "fake-analyst");
    assert_eq!(session.step, "spec");
    assert_eq!(session.harness, "fake");
    assert_eq!(session.live, None, "the agent step is over");
    let transcript = client.transcript(&execution, &session.agent).unwrap();
    assert_eq!(transcript.agent, session.agent);
    assert!(
        transcript.entries.iter().any(|e| matches!(
            &e.item,
            TranscriptItem::AgentMessage { text } if text == "Plan written."
        )),
        "{transcript:?}"
    );
    let late = client.send_message(
        &execution,
        &session.agent,
        OutgoingMessage {
            text: "late".into(),
            ..OutgoingMessage::default()
        },
    );
    assert!(late.is_ok(), "it takes the conversation up again: {late:?}");

    // A free chat with the root folder's `chat` agent: text and an image.
    let chat = client.create_chat(&project, NewChat::default()).unwrap();
    let delivery = client
        .send_chat(
            &chat,
            OutgoingMessage {
                text: "Where do we stand?".into(),
                images: vec![ImageAttachment {
                    name: "image-1.png".into(),
                    media_type: "image/png".into(),
                    bytes: PNG.to_vec(),
                }],
                hold: false,
                id: None,
            },
        )
        .unwrap();
    assert_eq!(delivery, MessageDelivery::Immediate);
    let detail = poll("the chat answer", || {
        client
            .chat(&chat)
            .ok()
            .filter(|d| d.live.is_some_and(|l| !l.busy) && d.entries.len() > 2)
    });
    assert_eq!(detail.summary.title, "Where do we stand?");
    assert!(detail.home.ends_with(PROJECT), "{}", detail.home);
    let human = detail
        .entries
        .iter()
        .find_map(|e| match &e.item {
            TranscriptItem::HumanMessage { attachments, .. } => Some(attachments.len()),
            _ => None,
        })
        .expect("the user message");
    assert_eq!(human, 1);
    assert!(
        honeypot_view::viewmodel::chat_messages(&detail.entries)
            .iter()
            .any(|m| matches!(m, honeypot_view::viewmodel::ChatMessage::Agent { text, .. } if text.iter().any(|t| t == "Plan written."))),
        "{detail:?}"
    );
    commands_a_conversation(&client, &chat);

    let chats = client.chats(&project).unwrap();
    assert_eq!(chats.len(), 1, "{chats:?}");
    assert_eq!(chats[0].id, chat);

    // The image comes back from the chat's attachments, and the session can be stopped.
    let file = honeypot_view::viewmodel::chat_messages(&detail.entries)
        .into_iter()
        .find_map(|m| match m {
            honeypot_view::viewmodel::ChatMessage::User { images, .. } => images.into_iter().next(),
            _ => None,
        })
        .expect("the image of the message");
    let bytes = client
        .attachment(&AttachmentSource::Chat(chat.clone()), &file.file)
        .unwrap();
    assert_eq!(bytes, PNG);
    client.stop_chat(&chat).unwrap();
    poll("the chat to stop", || {
        client.chat(&chat).ok().filter(|d| d.live.is_none())
    });

    drop(client);
    drop(service);
}

/// The commands on a chat whose turn is over, on the routes of the real service.
fn commands_a_conversation(client: &HttpClient, chat: &honeypot_core::ChatId) {
    fn code<T: std::fmt::Debug>(result: ClientResult<T>) -> String {
        match result {
            Err(ClientError::Api { code, .. }) => code,
            other => panic!("{other:?}"),
        }
    }
    let talk = ConversationRef::Chat(chat.clone());
    let detail = client.chat(chat).unwrap();
    assert!(detail.conversation.controls.stop_turn, "{detail:?}");
    let settings = client
        .change_settings(
            &talk,
            &SettingsChange {
                mode: Some(AccessMode::EditFreely),
                ..SettingsChange::default()
            },
        )
        .unwrap();
    assert_eq!(settings.mode, AccessMode::EditFreely);
    let detail = client.chat(chat).unwrap();
    assert_eq!(detail.conversation.settings, settings);

    let sent = detail
        .entries
        .iter()
        .find_map(|e| match &e.item {
            TranscriptItem::HumanMessage { id, .. } => Some(id.clone()),
            _ => None,
        })
        .expect("the user message");
    assert_eq!(code(client.stop_turn(&talk)), "no_turn");
    assert_eq!(
        code(client.edit_message(&talk, &sent, "Too late")),
        "message_delivered"
    );
    assert_eq!(
        code(client.remove_message(&talk, &sent)),
        "message_delivered"
    );
    assert_eq!(
        code(client.send_message_now(&talk, &sent)),
        "message_delivered"
    );

    // The service of these tests knows no sign-in: it never asks a CLI of this machine.
    assert_eq!(code(client.sign_in("claude")), "sign_in_unsupported");
    assert_eq!(code(client.start_sign_in("claude")), "sign_in_unsupported");
}

#[test]
fn edits_the_root_folder_through_the_real_service() {
    use config::{
        ConfigClient, DeleteOutcome, NewAgentSource, NewOrchestrationSource, WriteOutcome,
    };

    let tmp = tempfile::tempdir().unwrap();
    let (root, layout) = prepare(tmp.path());
    let service = Running::start(&root, layout.clone());
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://{}", service.addr),
        token: None,
        token_file: Some(layout.api_token_file()),
    });
    let project = ProjectId::from(PROJECT);
    client.add_project(&project).unwrap();

    // Project: read, a stale hash is a conflict, the right one saves.
    let file = client.project_config(&project).unwrap();
    assert_eq!(file.config.name, "Demo");
    let mut draft = file.config.clone();
    draft.max_agents = Some(2);
    assert!(matches!(
        client
            .save_project_config(&project, "stale", &draft)
            .unwrap(),
        WriteOutcome::Conflict { .. }
    ));
    let WriteOutcome::Saved(saved) = client
        .save_project_config(&project, &file.hash, &draft)
        .unwrap()
    else {
        panic!("saved expected");
    };
    assert_ne!(saved.hash, file.hash);
    assert_eq!(
        client.project_config(&project).unwrap().config.max_agents,
        Some(2)
    );
    let repos = client.repos_status(&project).unwrap();
    assert_eq!(repos[0].branch.as_deref(), Some("main"));

    // Agent: a template, used by an orchestration, so deleting it asks first.
    let created = client
        .create_agent(
            None,
            &NewAgentSource::Template {
                template: "developer".into(),
                name: "builder".into(),
            },
        )
        .unwrap();
    assert!(matches!(created, WriteOutcome::Saved(_)), "{created:?}");
    let flow = "name: build-flow\nsteps:\n  - id: build\n    type: agent\n    agent: builder\n    input: task.md\n";
    assert!(matches!(
        client
            .create_orchestration(None, &NewOrchestrationSource::Text(flow.into()))
            .unwrap(),
        WriteOutcome::Saved(_)
    ));
    let agent = client.agent_file("builder", None).unwrap();
    assert_eq!(agent.used_by[0].name, "build-flow");
    assert!(matches!(
        client.delete_agent("builder", None, false).unwrap(),
        DeleteOutcome::InUse(_)
    ));

    // Orchestration: an unknown agent is reported on its line.
    let broken = flow.replace("agent: builder", "agent: ghost");
    let diagnostics = client
        .validate_orchestration(None, Some("build-flow"), &broken)
        .unwrap();
    assert!(
        diagnostics.iter().any(|d| d.line == Some(5)),
        "{diagnostics:?}"
    );
    let orchestration = client.orchestration_file("build-flow", None).unwrap();
    assert!(matches!(
        client
            .save_orchestration("build-flow", None, &orchestration.hash, &broken)
            .unwrap(),
        WriteOutcome::Invalid(_)
    ));
    assert_eq!(
        client
            .delete_orchestration("build-flow", None, false)
            .unwrap(),
        DeleteOutcome::Deleted
    );
    assert_eq!(
        client.delete_agent("builder", None, false).unwrap(),
        DeleteOutcome::Deleted
    );

    drop(client);
    drop(service);
}

#[test]
fn cancels_relaunches_and_reads_the_history_of_a_task_of_the_real_service() {
    let tmp = tempfile::tempdir().unwrap();
    let (root, layout) = prepare(tmp.path());
    let service = Running::start(&root, layout.clone());
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://{}", service.addr),
        token: None,
        token_file: Some(layout.api_token_file()),
    });
    let project = ProjectId::from(PROJECT);
    client.add_project(&project).unwrap();
    // The app sets no ticket: create the task as another client of the API would.
    let created = client
        .send(
            reqwest::Method::POST,
            &format!("/projects/{PROJECT}/tasks"),
            Some(&serde_json::json!({
                "title": "Say hello",
                "description": "Print hello on start.",
                "success_criteria": ["the greeting is printed"],
                "ticket_url": "https://example.com/T-1",
            })),
        )
        .unwrap();
    let created: serde_json::Value = serde_json::from_str(&created).unwrap();
    let task = TaskId::from(created["id"].as_str().expect("an id"));
    client.start_execution(&task, fake_flow()).unwrap();
    poll("the review gate", || {
        client.inbox().unwrap().into_iter().next()
    });
    let first = client.execution(&task).unwrap().expect("an execution");

    // Who worked on the step, and where: the cockpit opens the worktree from there.
    let agents = first.step_agents.get("spec").expect("the agents of `spec`");
    assert_eq!(agents[0].name, "fake-analyst");
    assert_eq!(agents[0].harness, "fake");
    assert!(
        first.workdirs.iter().any(|d| Path::new(d).is_dir()),
        "{:?}",
        first.workdirs
    );
    assert!(client.quotas().is_ok());

    // The task's description, criteria, ticket and history.
    let info = client.task_info(&task).unwrap();
    assert_eq!(info.description, "Print hello on start.");
    assert_eq!(info.criteria, ["the greeting is printed"]);
    assert_eq!(info.ticket.as_deref(), Some("https://example.com/T-1"));
    assert_eq!(info.executions.len(), 1, "{:?}", info.executions);

    // Cancel the whole execution: it ends cancelled; a second cancel is refused.
    client.cancel_execution(&first.id).unwrap();
    poll("the cancellation", || {
        let status = client.execution(&task).unwrap()?.status;
        (status == ExecutionStatus::Cancelled).then_some(())
    });
    assert!(client.cancel_execution(&first.id).is_err());

    // Relaunch the ended task: a second execution; the first stays readable.
    let second = client.start_execution(&task, fake_flow()).unwrap();
    assert_ne!(second, first.id);
    let info = poll("the second execution", || {
        let info = client.task_info(&task).unwrap();
        (info.executions.len() == 2).then_some(info)
    });
    assert_eq!(info.executions[0].id, second, "newest first");
    let older = client.execution_by_id(&task, &first.id).unwrap();
    assert_eq!(older.id, first.id);
    assert_eq!(older.status, ExecutionStatus::Cancelled);

    drop(client);
    drop(service);
}

/// The machine settings screen and the notifier against the real service: read, save, refuse,
/// and the harness health without any LLM call.
#[test]
fn machine_settings_round_trip_through_the_real_service() {
    let tmp = tempfile::tempdir().unwrap();
    let (root, layout) = prepare(tmp.path());
    let service = Running::start(&root, layout.clone());
    let client = HttpClient::new(ServiceAddress {
        base_url: format!("http://{}", service.addr),
        token: None,
        token_file: Some(layout.api_token_file()),
    });

    let view = client.global_settings().unwrap();
    assert_eq!(view.active_root, root);
    assert_eq!(view.root_source, RootSource::Override);
    assert!(view.settings.notifications.approval);

    let mut settings = view.settings.clone();
    settings.notifications.question = false;
    settings.harness_limits.total = Some(2);
    settings.language = Some("fr".into());
    let saved = client.save_global_settings(settings.clone()).unwrap();
    assert_eq!(saved.settings, settings);
    assert_eq!(MachineSettings::load(&layout).unwrap(), settings);
    assert!(
        !client
            .global_settings()
            .unwrap()
            .settings
            .notifications
            .question
    );

    settings.language = Some("de".into());
    let Err(ClientError::Api { code, .. }) = client.save_global_settings(settings) else {
        panic!("an unknown language is refused");
    };
    assert_eq!(code, "invalid_language");

    let health = client.harness_health().unwrap();
    let names: Vec<&str> = health.iter().map(|h| h.harness.as_str()).collect();
    assert_eq!(names, ["claude", "codex", "antigravity", "opencode", "pi"]);

    drop(client);
    drop(service);
}
