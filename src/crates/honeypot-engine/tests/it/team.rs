//! The agent tree: every agent may create agents, sleeps while they work, and is woken up
//! with their results.

use crate::common::*;
use honeypot_core::{
    AccessMode, ExecutionEvent, ExecutionId, ExecutionStatus, HumanAnswer, HumanRequestKind,
    PermissionDecision, RequestId, SettingsChange,
};
use honeypot_engine::tools::{AgentId, AgentStatus, ToolErrorCode, ToolResponse};
use honeypot_engine::{Caller, EngineEvent, ToolRequest, WorkspaceMode};
use tokio::sync::broadcast;

const SOLO: &str = r#"
name: solo
steps:
  - id: work
    type: agent
    agent: dev
"#;

const FULL: &str = concat!(
    "permissions: { edit_files: allow, run_commands: allow, network: allow, ",
    "delete_files: allow, git_push: allow }\n",
);

/// Blocks on a permission, then reports.
const ASKS: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Report of the helper." }
"#;

/// The next permission request: the request and the agent that asks.
async fn next_permission(
    rx: &mut broadcast::Receiver<EngineEvent>,
    id: &ExecutionId,
) -> (RequestId, AgentId) {
    next_journal(rx, id, |e| match e {
        ExecutionEvent::PermissionRequested { request, agent, .. } => {
            Some((request.clone(), AgentId::from(agent.as_str())))
        }
        _ => None,
    })
    .await
}

async fn asleep(rx: &mut broadcast::Receiver<EngineEvent>, id: &ExecutionId, who: &str) {
    next_journal(rx, id, |e| match e {
        ExecutionEvent::AgentStatusChanged { agent, status, .. }
            if agent == who && *status == honeypot_core::AgentRunStatus::Asleep =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
}

fn spawn(profile: &str, key: Option<&str>) -> ToolRequest {
    ToolRequest::SpawnAgent {
        agent: profile.into(),
        prompt: "help".into(),
        repo: None,
        key: key.map(str::to_owned),
        label: Some("Helping".into()),
        worktree: None,
        items: Vec::new(),
        optional: false,
        early_result: false,
        worker: false,
        runs_on: Default::default(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_step_agent_sleeps_while_its_agent_works_and_wakes_with_the_result() {
    // One slot: the helper only runs because the sleeping agent gave its place.
    let f = Fixture::no_repos(&[("dev", ""), ("helper", "")], &[("solo", SOLO)], Some(1));
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "part A", key: a, worker: true } }
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: helper, prompt: "part A", key: a } }
  - events:
      - { type: message, text: "All done." }
"#,
    );
    f.router.script(
        "helper",
        "turns:\n  - events:\n      - { type: message, text: \"Part A is ready.\" }\n",
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    asleep(&mut rx, &id, "dev-1").await;
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    // Same key: one helper only.
    assert_eq!(f.router.sessions_of("helper").len(), 1);
    let dev = &f.router.sessions_of("dev")[0];
    assert_eq!(dev.prompts.len(), 2);
    assert!(dev.prompts[1].contains("helper-2 (succeeded)"));
    assert!(dev.prompts[1].contains("Part A is ready."));
    // The journal says who leaves the list of the user at its end.
    assert!(state.agents["helper-2"].worker);
    assert!(!state.agents["dev-1"].worker);
    assert_eq!(f.replay(&id), state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tree_has_limits_and_stops_as_a_branch() {
    let f = Fixture::no_repos(&[("dev", ""), ("helper", "")], &[("solo", SOLO)], None);
    f.router.script("dev", ASKS);
    f.router.script("helper", ASKS);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let tools = f.engine.tools();
    let caller = |agent: &AgentId| Caller {
        execution: id.clone(),
        agent: agent.clone(),
    };
    let (dev_request, dev) = next_permission(&mut rx, &id).await;

    let error = tools
        .call(&caller(&dev), spawn("nobody", None))
        .await
        .unwrap_err();
    assert_eq!(error.code, ToolErrorCode::Forbidden);
    assert!(error.message.contains("helper"), "{error}");

    // dev > helper > helper > helper, and no further.
    let mut chain = vec![dev.clone()];
    for _ in 0..3 {
        let parent = chain.last().unwrap().clone();
        let spawned = tools
            .spawn_agent(&caller(&parent), "helper", "help", None)
            .await
            .unwrap();
        let (_, asking) = next_permission(&mut rx, &id).await;
        assert_eq!(asking, spawned);
        chain.push(spawned);
    }
    let error = tools
        .call(&caller(&chain[3]), spawn("helper", None))
        .await
        .unwrap_err();
    assert_eq!(error.code, ToolErrorCode::Refused);
    let agents = tools.list_agents(&caller(&dev)).await.unwrap();
    let last = agents.iter().find(|a| a.id == chain[3]).unwrap();
    assert_eq!(last.parent.as_ref(), Some(&chain[2]));

    // An agent has no power over the agents above it.
    let error = tools
        .call(
            &caller(&chain[2]),
            ToolRequest::StopAgent {
                agent: chain[1].clone(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ToolErrorCode::InvalidInput);

    // Stopping an agent stops everything below it, and withdraws what they asked.
    let stopped = tools
        .call(
            &caller(&dev),
            ToolRequest::StopAgent {
                agent: chain[1].clone(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        stopped,
        ToolResponse::Stopped {
            agents: chain[1..].to_vec()
        }
    );
    let pending: Vec<RequestId> = handle.state().pending.keys().cloned().collect();
    assert_eq!(pending, std::slice::from_ref(&dev_request));
    let read = tools
        .call(
            &caller(&dev),
            ToolRequest::ReadResult {
                agent: chain[3].clone(),
            },
        )
        .await
        .unwrap();
    let ToolResponse::AgentResult { status, result } = read else {
        panic!("unexpected {read:?}");
    };
    assert_eq!(status, AgentStatus::Failed);
    assert_eq!(result.unwrap().error.unwrap(), "stopped by dev-1");

    f.engine
        .answer_permission(&id, &dev_request, PermissionDecision::AllowOnce)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    // It stopped them itself: nothing to wake it up for.
    assert_eq!(f.router.sessions_of("dev")[0].prompts.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_never_gets_more_rights_than_its_parent() {
    let child = format!("harness: codex\n{FULL}");
    let f = Fixture::no_repos(
        &[
            ("dev", "permissions:\n  run_commands: deny\n"),
            ("helper", &child),
        ],
        &[("solo", SOLO)],
        None,
    );
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "test it" } }
  - events:
      - { type: message, text: "Done." }
"#,
    );
    f.router.script("helper", ASKS);
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let journal = std::fs::read_to_string(f.journal_path(&id)).unwrap();
    assert!(journal.contains("Permission p1 denied."));
    assert_eq!(
        f.router.sessions_of("helper")[0].spec.codex_full_access,
        Some(false)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_with_full_access_creates_agents_that_ask_nothing() {
    let full = format!("harness: codex\n{FULL}");
    let f = Fixture::no_repos(
        &[
            ("dev", &full),
            ("helper", "harness: codex"),
            (
                "careful",
                "harness: codex\npermissions:\n  run_commands: deny\n",
            ),
        ],
        &[("solo", SOLO)],
        None,
    );
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "test it" } }
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: careful, prompt: "test it" } }
  - events:
      - { type: message, text: "Done." }
"#,
    );
    f.router.script("helper", ASKS);
    f.router.script("careful", ASKS);
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    // Nobody answers a request: there is none.
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let events = f.journal(&id);
    let asked = |e: &ExecutionEvent| matches!(e, ExecutionEvent::PermissionRequested { .. });
    assert!(!events.iter().any(|e| asked(&e.event)));
    let full = honeypot_core::AccessMode::Full;
    let settings = honeypot_core::projection::agent_settings(&events, "helper-2");
    assert_eq!(settings.mode, full);
    // What a profile denies stays denied.
    let journal = std::fs::read_to_string(f.journal_path(&id)).unwrap();
    assert_eq!(journal.matches("Permission p1 denied.").count(), 1);
    for (name, full) in [("dev", true), ("helper", true), ("careful", false)] {
        assert_eq!(
            f.router.sessions_of(name)[0].spec.codex_full_access,
            Some(full),
            "{name}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_access_codex_refuses_agent_launch_and_direct_artifact_patch_without_asking() {
    let f = Fixture::no_repos(
        &[("dev", ""), ("patcher", "harness: codex")],
        &[("solo", SOLO)],
        None,
    );
    f.router.script(
        "dev",
        "
turns:
  - events: [{type: message, text: Ready}]
    hang: true
  - events: [{type: message, text: Done}]
  - events: [{type: message, text: Result received}]
",
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    next_journal(&mut rx, &id, |event| {
        matches!(event, ExecutionEvent::AgentMessage { text, .. } if text == "Ready").then_some(())
    })
    .await;

    f.engine
        .change_settings(
            &id,
            "dev-1",
            &SettingsChange {
                mode: Some(AccessMode::Full),
                ..SettingsChange::default()
            },
        )
        .unwrap();
    let artifact = f.artifacts_dir(&id).join("task.md");
    let script = serde_json::json!({"turns": [{"events": [
        {"type": "permission_requested", "request_id": "allow", "tool": "Bash", "input": {"command": "npm test"}},
        {"type": "permission_requested", "request_id": "launch", "tool": "Bash", "input": {"command": "codex exec hello"}},
        {"type": "permission_requested", "request_id": "edit", "tool": "Edit", "input": {"file_path": artifact}},
        {"type": "permission_requested", "request_id": "delete", "tool": "Delete", "input": {"file_path": artifact}},
        {"type": "message", "text": "Patch checked"}
    ]}]}).to_string();
    f.router.script("patcher", &script);
    let caller = Caller {
        execution: id.clone(),
        agent: AgentId::from("dev-1"),
    };
    f.engine
        .tools()
        .call(&caller, spawn("patcher", None))
        .await
        .unwrap();
    next_journal(&mut rx, &id, |event| {
        matches!(event, ExecutionEvent::AgentMessage { text, .. } if text == "Patch checked")
            .then_some(())
    })
    .await;
    f.engine.stop_turn(&id, "dev-1").unwrap();
    next_journal(&mut rx, &id, |event| {
        matches!(event, ExecutionEvent::AgentTurnStopped { .. }).then_some(())
    })
    .await;
    f.engine
        .send_message(&id, "dev-1", "Finish.".into(), false)
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);

    assert_eq!(
        f.router.sessions_of("patcher")[0].spec.codex_full_access,
        Some(true)
    );
    let journal = f.journal(&id);
    assert!(
        !journal
            .iter()
            .any(|entry| matches!(entry.event, ExecutionEvent::PermissionRequested { .. }))
    );
    let denials: Vec<_> = journal
        .iter()
        .filter_map(|entry| match &entry.event {
            ExecutionEvent::AgentMessage { text, .. } if text.starts_with("Permission ") => {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        denials,
        [
            "Permission launch denied.",
            "Permission edit denied.",
            "Permission delete denied."
        ]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_wakes_a_sleeping_agent() {
    let f = Fixture::no_repos(&[("dev", ""), ("helper", "")], &[("solo", SOLO)], None);
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "part A" } }
  - events:
      - { type: message, text: "I read your message." }
  - events:
      - { type: message, text: "I read the helper." }
  - events:
      - { type: message, text: "All done." }
"#,
    );
    f.router.script("helper", ASKS);
    let mut rx = f.engine.subscribe();
    let mut sleeps = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, helper) = next_permission(&mut rx, &id).await;
    asleep(&mut sleeps, &id, "dev-1").await;

    f.engine
        .send_message(&id, "dev-1", "How is it going?".into(), false)
        .unwrap();
    asleep(&mut sleeps, &id, "dev-1").await;
    f.engine
        .tools()
        .call(
            &Caller {
                execution: id.clone(),
                agent: helper,
            },
            ToolRequest::SendMessage {
                to: "dev-1".into(),
                text: "Half way.".into(),
                needs_reply: true,
                reply_to: None,
                wait_seconds: None,
                reply_within: None,
            },
        )
        .await
        .unwrap();
    asleep(&mut sleeps, &id, "dev-1").await;
    f.engine
        .answer_permission(&id, &request, PermissionDecision::AllowOnce)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let prompts = &f.router.sessions_of("dev")[0].prompts;
    assert_eq!(prompts.len(), 4);
    assert_eq!(prompts[1], "How is it going?");
    assert!(prompts[2].contains("Half way."));
    assert!(prompts[3].contains("Report of the helper."));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_agents_of_a_failed_agent_are_stopped() {
    let f = Fixture::no_repos(&[("dev", ""), ("helper", "")], &[("solo", SOLO)], None);
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "part A" } }
      - { type: error, message: boom }
"#,
    );
    f.router.script("helper", ASKS);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let request = next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::HumanRequested { request, kind, .. }
            if *kind == HumanRequestKind::StepFailure =>
        {
            Some(request.clone())
        }
        _ => None,
    })
    .await;
    let agents = f
        .engine
        .tools()
        .list_agents(&Caller {
            execution: id.clone(),
            agent: AgentId::from("dev-1"),
        })
        .await
        .unwrap();
    assert!(agents.iter().all(|a| a.status == AgentStatus::Failed));
    assert_eq!(handle.state().pending.len(), 1);
    f.engine
        .answer_human(&id, &request, HumanAnswer::Abort)
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Cancelled);
}
