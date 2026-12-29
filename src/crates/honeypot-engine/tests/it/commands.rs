//! What agents and chats offer after a `/`, whether they run or not.

use crate::common::*;
use honeypot_core::{ChatId, ExecutionStatus, HarnessKind};
use honeypot_engine::chat::{CHAT_AGENT, ChatSpec, default_chat_agent};
use honeypot_engine::{EngineError, WorkspaceMode};

const SOLO: &str = "
name: solo
steps:
  - id: work
    type: agent
    agent: dev
";

const TEAM: &str = "
name: team
steps:
  - id: child
    type: orchestration
    use: solo
";

const SCRIPT: &str = "
turns:
  - events: [{ type: message, text: Done. }]
commands:
  - { name: review, description: Reviews. }
";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_agent_lists_its_commands_where_it_worked() {
    let f = Fixture::new(&[("dev", "")], &[("solo", SOLO), ("team", TEAM)], None);
    f.router.script("dev", SCRIPT);
    let handle = f.start("team", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let before = f.journal(&id).len();

    let folder = f.folder_of(&id);
    let commands = f.engine.agent_commands(&id, &folder, "dev-1").await;
    assert_eq!(commands.unwrap()[0].name, "review");
    let worked = &f.router.sessions_of("dev")[0].spec.workdir;
    let asked = f.router.asked();
    assert_eq!(asked[0].workdir, *worked);
    assert!(asked[0].mcp_config.is_none() && asked[0].resume.is_none());

    // Reading them changed nothing.
    assert_eq!(f.journal(&id).len(), before);
    assert_eq!(f.router.sessions().len(), 1);

    let unknown = f.engine.agent_commands(&id, &folder, "dev-9").await;
    assert!(matches!(unknown, Err(EngineError::UnknownAgent(_))));
    std::fs::remove_dir_all(worked).unwrap();
    let gone = f.engine.agent_commands(&id, &folder, "dev-1").await;
    assert!(matches!(gone, Err(EngineError::WorkspaceGone)), "{gone:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_lists_its_commands_before_its_first_message() {
    let f = Fixture::new(&[("dev", "")], &[], None);
    f.router.script(CHAT_AGENT, SCRIPT);
    let spec = ChatSpec {
        read_only: false,
        project: f.project(),
        chat: ChatId::new(),
        home: f.config_root.join("projects").join(PROJECT),
        repos: vec![f.repo.clone()],
        agent: default_chat_agent(HarnessKind::Fake, None),
    };
    let commands = f.engine.chat_commands(&spec).await.unwrap();
    assert_eq!(commands[0].name, "review");
    assert_eq!(f.router.asked()[0].additional_dirs, spec.repos);
    assert!(f.engine.chat_session(&spec.chat).is_none());
    assert!(!f.layout.chat_events(&spec.project, &spec.chat).exists());
}
