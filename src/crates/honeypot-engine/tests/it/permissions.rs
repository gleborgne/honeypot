//! Permission requests and `ask_human`.

use crate::common::*;
use honeypot_core::{
    ExecutionEvent, ExecutionStatus, HumanAnswer, HumanRequestKind, TaskUpdateKind,
};
use honeypot_engine::WorkspaceMode;

use crate::engine::approve;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn permissions_and_ask_human_round_trip() {
    let orchestration = r#"
name: perms
steps:
  - id: work
    type: agent
    agent: dev
"#;
    let f = Fixture::no_repos(&[("dev", "")], &[("perms", orchestration)], Some(1));
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: tool_call, id: a1, name: ask_human, input: { question: "Which port?" } }
      - { type: tool_call, id: s1, name: write_note, input: { topic: api, text: "Port 8080." } }
      - { type: tool_call, id: s2, name: write_note, input: { topic: api, text: "The API answers.", for_human: milestone } }
      - { type: tool_call, id: s3, name: write_note, input: { topic: api, text: "@LONG@", for_human: warning } }
      - { type: message, text: "OK" }
"#
        .replace("@LONG@", &"too long ".repeat(100))
        .as_str(),
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("perms", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let request = next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::PermissionRequested { request, tool, .. } if tool == "Bash" => {
            Some(request.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(handle.state().status(), ExecutionStatus::WaitingAnswer);
    // A human answer to a permission is refused.
    assert!(f.engine.answer_human(&id, &request, approve()).is_err());
    f.engine
        .answer_permission(&id, &request, honeypot_core::PermissionDecision::AllowOnce)
        .unwrap();
    let (request, kind, _) = next_human(&mut rx, &id).await;
    assert_eq!(kind, HumanRequestKind::AskHuman);
    f.engine
        .answer_human(
            &id,
            &request,
            HumanAnswer::Reply {
                text: "8080".into(),
            },
        )
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    // `runs/<id>` and `notes` are in the folder of the task.
    let task = f.execution_dir(&id).join("../..");
    let notes = std::fs::read_to_string(task.join("notes/api.md")).unwrap();
    assert!(notes.starts_with("**dev-1, ") && notes.contains("Port 8080."));
    // The one for the human is in the notes too, and in the journal.
    assert!(notes.contains("The API answers.") && !notes.contains("too long"));
    let told: Vec<_> = f
        .journal(&id)
        .into_iter()
        .filter_map(|e| match e.event {
            ExecutionEvent::TaskUpdate(update) => Some((update.kind, update.agent, update.text)),
            _ => None,
        })
        .collect();
    let update = (
        TaskUpdateKind::Milestone,
        "dev-1".into(),
        "The API answers.".into(),
    );
    assert_eq!(told, [update]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tool_refused_for_want_of_a_single_yes_is_said_and_the_run_goes_on() {
    let flow = "name: once\nsteps:\n  - { id: work, type: agent, agent: dev }\n";
    let f = Fixture::no_repos(&[("dev", "")], &[("once", flow)], Some(1));
    f.router.script(
        "dev",
        "turns: [{ events: [{ type: only_for_good, tool: Deploy }, { type: message, text: OK }] }]",
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("once", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let said = next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::AgentError { message, .. } => Some(message.clone()),
        _ => None,
    })
    .await;
    assert!(said.contains("Deploy"), "{said}");
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn read_only_requests_never_reach_the_human() {
    let orchestration = r#"
name: reads
steps:
  - id: work
    type: agent
    agent: dev
"#;
    let f = Fixture::no_repos(
        &[(
            "dev",
            "permissions:\n  run_commands: ['cargo *', 'git status*']\n",
        )],
        &[("reads", orchestration)],
        Some(1),
    );
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "cd src && ls crates 2>/dev/null; ls; git ls-files | grep -i cli" } }
      - { type: permission_requested, request_id: p2, tool: PowerShell, input: { command: "Get-ChildItem -Recurse | Select-String TODO" } }
      - { type: permission_requested, request_id: p3, tool: Bash, input: { command: "cargo test 2>&1 | tail -n 20" } }
      - { type: permission_requested, request_id: p4, tool: Read, input: { file_path: "src/lib.rs" } }
      - { type: message, text: "OK" }
"#,
    );
    let handle = f.start("reads", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert!(
        !f.journal(&id)
            .iter()
            .any(|e| matches!(e.event, ExecutionEvent::PermissionRequested { .. }))
    );
}
