//! An agent of another brand: created with `spawn_agent`, never with a command.

use crate::common::*;
use honeypot_core::{ExecutionEvent, ExecutionStatus, HarnessKind, PermissionDecision, RunsOn};
use honeypot_engine::tools::{AgentId, ToolErrorCode, ToolResponse};
use honeypot_engine::{Caller, ToolRequest, WorkspaceMode};

const SOLO: &str = r#"
name: solo
steps:
  - id: work
    type: agent
    agent: dev
"#;

/// Blocks on a permission until the test answers it, then reads the result of its agent.
const HOLDS: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Done." }
  - events:
      - { type: message, text: "I read the review." }
"#;

const REPORT: &str = "turns:\n  - events:\n      - { type: message, text: \"Reviewed.\" }\n";

const FULL_ACCESS: &str = "permissions: { edit_files: allow, run_commands: allow, network: allow, \
                           delete_files: allow, git_push: allow }";

fn on_codex(key: &str) -> ToolRequest {
    on(HarnessKind::Codex, "gpt-6", key)
}

fn on(harness: HarnessKind, model: &str, key: &str) -> ToolRequest {
    ToolRequest::SpawnAgent {
        agent: "helper".into(),
        prompt: "review".into(),
        repo: None,
        key: Some(key.into()),
        label: None,
        worktree: None,
        items: Vec::new(),
        optional: false,
        early_result: false,
        worker: false,
        runs_on: RunsOn {
            harness: Some(harness),
            model: Some(model.into()),
            effort: None,
        },
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_human_agrees_to_another_harness_and_sees_the_agent() {
    let agents = [("dev", ""), ("helper", "model: opus")];
    let f = Fixture::no_repos(&agents, &[("solo", SOLO)], None);
    f.router.script("dev", HOLDS);
    f.router.script("helper", REPORT);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let request_of = |wanted: &'static str| {
        move |e: &ExecutionEvent| match e {
            ExecutionEvent::PermissionRequested { request, tool, .. } if tool == wanted => {
                Some(request.clone())
            }
            _ => None,
        }
    };
    let held = next_journal(&mut rx, &id, request_of("Bash")).await;
    let caller = Caller {
        execution: id.clone(),
        agent: AgentId::from("dev-1"),
    };
    let tools = f.engine.tools();

    let ToolResponse::Agents {
        available,
        harnesses,
        ..
    } = tools
        .call(&caller, ToolRequest::ListAgents { models_of: None })
        .await
        .unwrap()
    else {
        panic!("not a list of agents");
    };
    let helper = available.iter().find(|p| p.name == "helper").unwrap();
    assert_eq!(helper.harness, HarnessKind::Fake);
    assert_eq!(helper.model.as_deref(), Some("opus"));
    let here = [
        HarnessKind::Antigravity,
        HarnessKind::Codex,
        HarnessKind::Fake,
    ];
    assert_eq!(harnesses, here);

    // Refused: nothing is created.
    let ask = {
        let (tools, caller) = (f.engine.tools(), caller.clone());
        tokio::spawn(async move { tools.call(&caller, on_codex("review")).await })
    };
    let request = next_journal(&mut rx, &id, request_of("spawn_agent")).await;
    f.engine
        .answer_permission(&id, &request, PermissionDecision::Deny)
        .unwrap();
    let error = ask.await.unwrap().unwrap_err();
    assert_eq!(error.code, ToolErrorCode::Refused, "{error}");
    assert_eq!(tools.list_agents(&caller).await.unwrap().len(), 1);

    let ask = {
        let (tools, caller) = (f.engine.tools(), caller.clone());
        tokio::spawn(async move { tools.call(&caller, on_codex("review")).await })
    };
    let request = next_journal(&mut rx, &id, request_of("spawn_agent")).await;
    f.engine
        .answer_permission(&id, &request, PermissionDecision::AllowOnce)
        .unwrap();
    let ToolResponse::Spawned { agent, .. } = ask.await.unwrap().unwrap() else {
        panic!("not created");
    };
    // The same key: the same agent, and nothing to ask.
    let again = tools.call(&caller, on_codex("review")).await.unwrap();
    assert!(matches!(
        again,
        ToolResponse::Spawned { existing: true, .. }
    ));

    f.engine
        .answer_permission(&id, &held, PermissionDecision::AllowOnce)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let track = &state.agents[agent.as_str()];
    assert_eq!(track.harness, Some(HarnessKind::Codex));
    assert_eq!(track.parent.as_deref(), Some("dev-1"));
    let session = &f.router.sessions_of("helper")[0];
    assert_eq!(session.spec.model.as_deref(), Some("gpt-6"));
    assert_eq!(f.replay(&id), state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_access_starts_another_harness_without_asking() {
    let agents = [("dev", FULL_ACCESS), ("helper", "")];
    let f = Fixture::no_repos(&agents, &[("solo", SOLO)], None);
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "review", harness: codex, model: gpt-6 } }
  - events:
      - { type: message, text: "All done." }
"#,
    );
    f.router.script("helper", REPORT);
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let session = &f.router.sessions_of("helper")[0];
    assert_eq!(session.spec.model.as_deref(), Some("gpt-6"));

    // It was told how, and not to go another way.
    let dev = &f.router.sessions_of("dev")[0];
    assert!(dev.prompts[0].contains("## Other agents"));
    assert!(dev.prompts[0].contains("`harness` and `model`"));
    assert!(dev.prompts[1].contains("Reviewed."));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_command_that_starts_an_agent_is_denied_unless_a_rule_names_it() {
    let named = r#"permissions: { run_commands: ["codex exec *"] }"#;
    for (rules, allowed) in [(FULL_ACCESS, false), (named, true)] {
        let f = Fixture::no_repos(&[("dev", rules)], &[("solo", SOLO)], None);
        f.router.script("dev", HOLDS);
        let mut rx = f.engine.subscribe();
        let handle = f.start("solo", WorkspaceMode::CurrentBranch);
        let id = handle.id().clone();
        next_journal(&mut rx, &id, |e| match e {
            ExecutionEvent::AgentSessionStarted { .. } => Some(()),
            _ => None,
        })
        .await;
        let caller = Caller {
            execution: id.clone(),
            agent: AgentId::from("dev-1"),
        };
        let request = ToolRequest::RequestPermission {
            tool: "Bash".into(),
            input: serde_json::json!({ "command": "codex exec 'review this'" }),
        };
        let answer = tokio::time::timeout(TIMEOUT, f.engine.tools().call(&caller, request))
            .await
            .expect("nobody is asked")
            .unwrap();
        let ToolResponse::Permission { decision } = answer else {
            panic!("not a decision");
        };
        assert_eq!(decision != PermissionDecision::Deny, allowed, "{rules}");
        f.engine.cancel(&id).await.ok();
        finish(handle).await;
    }
}

/// Antigravity as well as Codex: the agent reads the names of the models, then chooses one. A
/// harness that is not on this machine is neither offered nor accepted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_picks_a_model_of_any_installed_harness() {
    let agents = [("dev", ""), ("helper", "")];
    let f = Fixture::no_repos(&agents, &[("solo", SOLO)], None);
    f.router.script("dev", HOLDS);
    f.router.script("helper", REPORT);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let asked = |e: &ExecutionEvent| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    };
    let held = next_journal(&mut rx, &id, asked).await;
    let caller = Caller {
        execution: id.clone(),
        agent: AgentId::from("dev-1"),
    };
    let tools = f.engine.tools();
    let ask = |kind| ToolRequest::ListAgents {
        models_of: Some(kind),
    };

    let answer = tools.call(&caller, ask(HarnessKind::Antigravity)).await;
    let ToolResponse::Agents {
        models: Some(models),
        ..
    } = answer.unwrap()
    else {
        panic!("no models");
    };
    let model = &models.models[0].id;
    assert_eq!(model, "antigravity-large");

    let error = tools.call(&caller, ask(HarnessKind::Pi)).await.unwrap_err();
    assert_eq!(error.code, ToolErrorCode::InvalidInput, "{error}");
    let missing = on(HarnessKind::Pi, "any", "missing");
    let error = tools.call(&caller, missing).await.unwrap_err();
    assert_eq!(error.code, ToolErrorCode::InvalidInput, "{error}");
    assert!(error.to_string().contains("antigravity, codex"), "{error}");

    let request = on(HarnessKind::Antigravity, model, "review");
    let agrees = async {
        let request = next_journal(&mut rx, &id, asked).await;
        let once = PermissionDecision::AllowOnce;
        f.engine.answer_permission(&id, &request, once).unwrap();
    };
    let (answer, ()) = tokio::join!(tools.call(&caller, request), agrees);
    let ToolResponse::Spawned { agent, .. } = answer.unwrap() else {
        panic!("not created");
    };
    f.engine
        .answer_permission(&id, &held, PermissionDecision::AllowOnce)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let track = &state.agents[agent.as_str()];
    assert_eq!(track.harness, Some(HarnessKind::Antigravity));
    let session = &f.router.sessions_of("helper")[0];
    assert_eq!(session.spec.model.as_deref(), Some("antigravity-large"));
}
