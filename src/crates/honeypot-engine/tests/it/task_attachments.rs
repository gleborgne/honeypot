//! The files attached to a task reach the agents next to `task.md` (§8).

use crate::common::*;
use honeypot_core::ExecutionStatus;
use honeypot_engine::{StartRequest, TaskSpec, WorkspaceMode};

const SOLO: &str = r#"
name: solo
steps:
  - id: work
    type: agent
    agent: dev
    input: task.md
"#;

const SCRIPT: &str = r#"
turns:
  - events:
      - { type: message, text: "Done." }
"#;

const NOTE: &str = "The files given with this task are in the `attachments/` folder next to this file; open those that matter.";

fn task(description: &str) -> TaskSpec {
    TaskSpec::new("Fix the header").with_description(description)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attachments_are_copied_next_to_task_md() {
    let f = Fixture::no_repos(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script("dev", SCRIPT);
    let task = task("The logo is cut off: ![capture 1](attachments/capture-1.png)");
    let folder = f.task_folder(&task);
    let dir = folder.files();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("capture-1.png"), b"png-bytes").unwrap();
    std::fs::write(dir.join("spec.md"), b"# Spec").unwrap();
    std::fs::write(dir.join("data"), b"no extension").unwrap();

    let handle = f
        .engine
        .start(StartRequest {
            folder: f.task_folder(&task),
            task,
            resolved: f.resolve("solo"),
            mode: WorkspaceMode::Worktree,
            repos: None,
            start_from: Vec::new(),
            commits: Default::default(),
        })
        .unwrap();
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    let artifacts = f.artifacts_dir(&id);
    assert_eq!(
        std::fs::read(artifacts.join("attachments").join("capture-1.png")).unwrap(),
        b"png-bytes"
    );
    for (file, bytes) in [("spec.md", &b"# Spec"[..]), ("data", b"no extension")] {
        assert_eq!(
            std::fs::read(artifacts.join("attachments").join(file)).unwrap(),
            bytes
        );
    }
    let task_md = std::fs::read_to_string(artifacts.join("task.md")).unwrap();
    assert!(task_md.contains("attachments/capture-1.png"), "{task_md}");
    assert!(task_md.contains(NOTE), "{task_md}");
    // The prompt of the agent gives the absolute folder.
    let prompt = &f.router.sessions_of("dev")[0].prompts[0];
    assert!(
        prompt.contains(&artifacts.join("attachments").display().to_string()),
        "{prompt}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn task_md_is_unchanged_without_attachments() {
    let f = Fixture::no_repos(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script("dev", SCRIPT);
    let task = task("Plain text.");
    let expected = task.to_markdown();
    let handle = f
        .engine
        .start(StartRequest {
            folder: f.task_folder(&task),
            task,
            resolved: f.resolve("solo"),
            mode: WorkspaceMode::Worktree,
            repos: None,
            start_from: Vec::new(),
            commits: Default::default(),
        })
        .unwrap();
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let artifacts = f.artifacts_dir(&id);
    assert_eq!(
        std::fs::read_to_string(artifacts.join("task.md")).unwrap(),
        expected
    );
    assert!(!artifacts.join("attachments").exists());
}
