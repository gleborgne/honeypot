//! The run of a reviewer: in the folders of another run, and it only reads.

use honeypot_config::review_run::{built_in_reviewer, review_run};
use honeypot_core::{ExecutionEvent, ExecutionId, ExecutionState, ExecutionStatus, HarnessKind};
use honeypot_engine::{ExecutionHandle, ReviewRequest, TaskSpec, WorkspaceMode};

use honeypot_store::TaskLayout;

use crate::common::*;

const WORK: &str = r#"
name: work
steps:
  - id: work
    type: agent
    agent: dev
"#;

const DEV: &str = r#"
turns:
  - events:
      - { type: message, text: "I trust my own reasoning." }
"#;

async fn worked() -> (Fixture, TaskLayout, ExecutionState) {
    let f = Fixture::new(&[("dev", "")], &[("work", WORK)], None);
    f.router.script("dev", DEV);
    let handle = f.start("work", WorkspaceMode::Worktree);
    let folder = f.folder_of(handle.id());
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    (f, folder, state)
}

fn review(
    f: &Fixture,
    folder: &TaskLayout,
    state: &ExecutionState,
) -> (ExecutionId, ExecutionHandle) {
    let id = ExecutionId::new();
    let task = TaskSpec::new("Review")
        .with_description("Read the changes.")
        .with_criteria(["The greeting is printed"]);
    let request = ReviewRequest {
        id: id.clone(),
        task,
        resolved: review_run(
            f.resolve("work").project,
            built_in_reviewer(HarnessKind::Fake),
        ),
        folder: folder.clone(),
        workspace: state.workspace.clone().unwrap(),
    };
    let handle = f.engine.start_review(request).unwrap();
    (id, handle)
}

fn messages(f: &Fixture, id: &ExecutionId) -> Vec<String> {
    let events = f.journal(id).into_iter();
    events
        .filter_map(|e| match e.event {
            ExecutionEvent::AgentMessage { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reviewer_works_in_the_same_folder_and_cannot_write() {
    let (f, folder, state) = worked().await;
    let place = &state.workspace.as_ref().unwrap().repos[0];
    let readme = place.workdir.join("README.md").display().to_string();
    let readme = readme.replace('\\', "/");
    f.router.script(
        "reviewer",
        &r#"
turns:
  - events:
      - { type: permission_requested, request_id: read, tool: Read, input: { file_path: "@README@" } }
      - { type: permission_requested, request_id: edit, tool: Write, input: { file_path: "@README@", content: "x" } }
      - { type: permission_requested, request_id: rm, tool: Bash, input: { command: "rm README.md" } }
      - { type: permission_requested, request_id: into, tool: Bash, input: { command: "git log > README.md" } }
      - { type: permission_requested, request_id: commit, tool: Bash, input: { command: "git commit -am x" } }
      - { type: permission_requested, request_id: other, tool: mcp__files__write, input: { path: "@README@" } }
      - { type: tool_call, id: a1, name: write_artifact, input: { name: notes.md, content: "x" } }
      - { type: tool_call, id: a2, name: write_note, input: { topic: api, text: "x" } }
      - { type: tool_call, id: a3, name: spawn_agent, input: { agent: dev, prompt: "Write it" } }
      - { type: tool_call, id: v1, name: submit_verdict, input: { verdict: changes_requested, points: ["One defect."], criteria: [{ id: 1, met: true }], remarks: [{ severity: grave, title: "No greeting", place: { path: src/main.rs, lines: "3" } }] } }
"#
        .replace("@README@", &readme),
    );
    let (id, handle) = review(&f, &folder, &state);
    let end = finish(handle).await;
    assert_finished(&end, ExecutionStatus::Succeeded);

    // Same folders, and no copy of them. No checkpoint either.
    assert_eq!(end.workspace, state.workspace);
    assert!(end.checkpoints.is_empty());
    let session = &f.router.sessions_of("reviewer")[0];
    assert_eq!(session.spec.workdir, place.workdir);
    assert!(session.spec.read_only && !session.spec.user_settings);
    assert!(!session.prompts[0].contains("reasoning"));
    assert!(!session.prompts[0].contains("spawn_agent"));

    // The fake says which of its requests were denied: all but the reading.
    let denied: Vec<_> = messages(&f, &id)
        .into_iter()
        .filter(|text| text.ends_with("denied."))
        .collect();
    let expected: Vec<_> = ["edit", "rm", "into", "commit", "other"]
        .map(|id| format!("Permission {id} denied."))
        .into();
    assert_eq!(denied, expected);
    assert!(end.pending.is_empty());

    // Its tools do not write in the task.
    let artifacts = f.artifacts_dir(&id);
    assert!(!artifacts.join("notes.md").exists());
    assert!(!f.execution_dir(&id).join("../../notes/api.md").exists());
    assert_eq!(f.router.sessions_of("dev").len(), 1);
    let verdict = std::fs::read_to_string(artifacts.join("verdict")).unwrap();
    assert!(verdict.contains("No greeting") && verdict.contains("grave"));
}

const WRONG: &str = r#"{ type: tool_call, id: v, name: submit_verdict, input: { verdict: approved, remarks: [{ severity: huge, title: "T" }] } }"#;
const RIGHT: &str = r#"{ type: tool_call, id: v, name: submit_verdict, input: { verdict: approved, criteria: [{ id: 1, met: true }] } }"#;
const SILENT: &str = r#"{ type: tool_call, id: v, name: submit_verdict, input: { verdict: approved, criteria: [] } }"#;
const TWICE: &str = r#"{ type: tool_call, id: v, name: submit_verdict, input: { verdict: approved, criteria: [{ id: 1, met: true }, { id: 1, met: false }] } }"#;

fn turns(events: &[&str]) -> String {
    let events: String = events.iter().map(|e| format!("      - {e}\n")).collect();
    format!(
        "turns:\n  - events:\n{events}  - events:\n      - {{ type: message, text: \"Bye.\" }}\n"
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wrong_answer_is_asked_again_once() {
    let (f, folder, state) = worked().await;
    // In the second review the third one is right, and too late.
    f.router
        .script("reviewer", &turns(&[WRONG, RIGHT]))
        .script("reviewer", &turns(&[WRONG, WRONG, RIGHT]));
    let end = finish(review(&f, &folder, &state).1).await;
    assert_finished(&end, ExecutionStatus::Succeeded);

    let (id, handle) = review(&f, &folder, &state);
    let end = finish(handle).await;
    assert_finished(&end, ExecutionStatus::Failed);
    assert!(!f.artifacts_dir(&id).join("verdict").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_that_leaves_a_criterion_out_is_asked_again() {
    let (f, folder, state) = worked().await;
    f.router
        .script("reviewer", &turns(&[SILENT, RIGHT]))
        .script("reviewer", &turns(&[SILENT, TWICE]));
    let (id, handle) = review(&f, &folder, &state);
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let verdict = std::fs::read_to_string(f.artifacts_dir(&id).join("verdict")).unwrap();
    assert!(verdict.contains("The greeting is printed"), "{verdict}");

    let (id, handle) = review(&f, &folder, &state);
    assert_finished(&finish(handle).await, ExecutionStatus::Failed);
    assert!(!f.artifacts_dir(&id).join("verdict").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reviewer_without_an_answer_is_asked_once_then_fails() {
    let (f, folder, state) = worked().await;
    let bye = r#"{ type: message, text: "All good." }"#;
    f.router.script("reviewer", &turns(&[bye]));
    let (_, handle) = review(&f, &folder, &state);
    // Nobody is asked what to do next.
    let end = finish(handle).await;
    assert_finished(&end, ExecutionStatus::Failed);
    let session = &f.router.sessions_of("reviewer")[0];
    assert_eq!(session.prompts.len(), 2);
    assert!(session.prompts[1].contains("submit_verdict"));
    assert!(!session.prompts[1].contains("write_artifact"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reviewer_without_quota_fails_at_once() {
    let (f, folder, state) = worked().await;
    f.router.script(
        "reviewer",
        "turns:\n  - events:\n      - { type: quota_exhausted }\n",
    );
    let end = finish(review(&f, &folder, &state).1).await;
    assert_finished(&end, ExecutionStatus::Failed);
    assert_eq!(f.router.sessions_of("reviewer").len(), 1);
}
