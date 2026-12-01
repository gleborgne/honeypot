//! Workspace preparation: a failed start leaves no worktree or branch behind.

// Helpers here and in `common` are not `#[test]` functions, so clippy's
// `allow-unwrap-in-tests` does not cover them.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use honeypot_config::model::RepoConfig;
use honeypot_engine::workspace::{Workspace, WorkspaceMode};
use honeypot_git::Repo;

use common::{git, init_repo};

fn repo(name: &str, path: &Path, setup: Option<&str>) -> RepoConfig {
    RepoConfig {
        name: name.into(),
        path: path.to_string_lossy().into_owned(),
        setup: setup.map(str::to_owned),
        checks: BTreeMap::new(),
    }
}

fn branches(dir: &Path) -> String {
    git(dir, &["branch", "--list"])
}

fn worktree_count(dir: &Path) -> usize {
    Repo::open(dir).unwrap().list_worktrees().unwrap().len()
}

#[test]
fn failed_setup_removes_worktrees_and_branches() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
    init_repo(&a);
    init_repo(&b);
    let exec_dir = tmp.path().join("exec");
    // `a` is prepared fine, then the setup of `b` fails after its worktree exists.
    let repos = [repo("a", &a, None), repo("b", &b, Some("exit 3"))];
    let err = Workspace::prepare(WorkspaceMode::Worktree, &repos, None, &exec_dir, "e1");
    assert!(err.is_err());
    for dir in [&a, &b] {
        assert!(!branches(dir).contains("hp/e1"), "{}", branches(dir));
        assert_eq!(worktree_count(dir), 1);
    }
    assert!(!exec_dir.join("worktrees").join("a").exists());
    assert!(!exec_dir.join("worktrees").join("b").exists());
}

#[test]
fn failed_worktree_add_keeps_a_branch_that_already_existed() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    init_repo(&a);
    git(&a, &["branch", "hp/e2"]);
    let exec_dir = tmp.path().join("exec");
    let repos = [repo("a", &a, None)];
    let err = Workspace::prepare(WorkspaceMode::Worktree, &repos, None, &exec_dir, "e2");
    assert!(err.is_err());
    // The branch was the user's: not deleted.
    assert!(branches(&a).contains("hp/e2"));
    assert_eq!(worktree_count(&a), 1);
}

#[test]
fn second_repo_failing_to_open_cleans_the_first() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    init_repo(&a);
    let missing = tmp.path().join("not-a-repo");
    std::fs::create_dir_all(&missing).unwrap();
    let exec_dir = tmp.path().join("exec");
    let repos = [repo("a", &a, None), repo("z", &missing, None)];
    let err = Workspace::prepare(WorkspaceMode::Worktree, &repos, None, &exec_dir, "e3");
    assert!(err.is_err());
    assert!(!branches(&a).contains("hp/e3"));
    assert_eq!(worktree_count(&a), 1);
}

#[test]
fn discard_removes_a_prepared_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    init_repo(&a);
    let exec_dir = tmp.path().join("exec");
    let repos = [repo("a", &a, None)];
    let ws = Workspace::prepare(WorkspaceMode::Worktree, &repos, None, &exec_dir, "e4").unwrap();
    assert!(branches(&a).contains("hp/e4"));
    assert_eq!(worktree_count(&a), 2);
    ws.discard();
    assert!(!branches(&a).contains("hp/e4"));
    assert_eq!(worktree_count(&a), 1);
}
