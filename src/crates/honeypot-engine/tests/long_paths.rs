//! Windows: an execution whose worktree and artifact paths go past 260 characters
//! runs end to end (fake harness). HoneyPot's own file I/O relies on absolute paths
//! (std adds the `\\?\` form), its git calls on `core.longpaths`, and shell actions get
//! `core.longpaths` through `GIT_CONFIG_*`.

#![cfg(windows)]
#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use honeypot_core::ExecutionStatus;
use honeypot_engine::WorkspaceMode;

const MAX_PATH: usize = 260;

fn len(path: &std::path::Path) -> usize {
    path.as_os_str().len()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn execution_with_paths_past_260_characters() {
    // Deep data folder: the worktree folder itself stays under the limit Git for
    // Windows puts on a worktree root (about 215 characters, see below), the files
    // inside it and the artifacts go past 260.
    let data = format!("{}/{}", "d".repeat(40), "e".repeat(30));
    let artifact = format!("{}.md", "a".repeat(120));
    let orchestration = format!(
        r#"
name: long
steps:
  - id: write
    type: agent
    agent: dev
    output: {artifact}
  - id: status
    type: action
    action: run_command
    command: git status --short
    output: status.txt
"#
    );
    let f = Fixture::new_in(&data, &[("dev", "")], &[("long", &orchestration)], Some(1));
    // A committed file deep in the repository.
    let deep_rel = format!("deep/{}/{}/file.txt", "x".repeat(70), "y".repeat(70));
    let deep_src = f.repo.join(&deep_rel);
    std::fs::create_dir_all(deep_src.parent().unwrap()).unwrap();
    std::fs::write(&deep_src, "deep\n").unwrap();
    git(&f.repo, &["add", "-A"]);
    git(&f.repo, &["commit", "-q", "-m", "deep file"]);

    f.router.script(
        "dev",
        &format!(
            r#"
turns:
  - events:
      - {{ type: tool_call, id: t1, name: write_artifact, input: {{ name: "{artifact}", content: "long" }} }}
      - {{ type: message, text: "Done." }}
"#
        ),
    );
    let handle = f.start("long", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    let worktree = f.execution_dir(&id).join("worktrees").join("app");
    assert!(len(&worktree) < MAX_PATH, "{}", len(&worktree));
    let deep = worktree.join(&deep_rel);
    assert!(len(&deep) > MAX_PATH, "{}", len(&deep));
    // `core.autocrlf` may turn the line ending into CRLF in the checkout.
    assert_eq!(std::fs::read_to_string(&deep).unwrap().trim_end(), "deep");

    let written = f.artifacts_dir(&id).join(&artifact);
    assert!(len(&written) > MAX_PATH, "{}", len(&written));
    assert_eq!(std::fs::read_to_string(&written).unwrap(), "long");
    // The shell action ran git in the worktree (clean: nothing to report).
    let status = f.artifacts_dir(&id).join("status.txt");
    assert!(status.is_file());
    assert!(!state.checkpoints.is_empty());
}

/// Git for Windows (2.5x) refuses a worktree whose root is longer than about 215
/// characters (`fatal: '$GIT_DIR' too big`), even with `core.longpaths`, and only
/// after it created the branch. The failed start must leave no `hp/` branch behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_worktree_start_leaves_no_branch() {
    let data = format!("{}/{}", "d".repeat(100), "e".repeat(100));
    let orchestration = "name: one\nsteps:\n  - id: s\n    type: human_gate\n";
    let f = Fixture::new_in(&data, &[], &[("one", orchestration)], Some(1));
    let Err(err) = f.try_start("one", WorkspaceMode::Worktree) else {
        // A git that accepts such a root: nothing to clean up.
        return;
    };
    assert!(err.to_string().contains("worktree"), "{err}");
    assert!(!git(&f.repo, &["branch", "--list"]).contains("hp/"));
    assert_eq!(
        git(&f.repo, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|l| l.starts_with("worktree "))
            .count(),
        1
    );
}
