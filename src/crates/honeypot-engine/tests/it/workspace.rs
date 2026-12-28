//! Workspace preparation: a failed start leaves no worktree or branch behind.

// Helpers here and in `common` are not `#[test]` functions, so clippy's
// `allow-unwrap-in-tests` does not cover them.

use std::collections::BTreeMap;
use std::path::Path;

use honeypot_config::model::RepoConfig;
use honeypot_core::ExecutionId;
use honeypot_engine::release::{
    KeepReason, ReleaseOutcome, ReleaseRepo, ReleaseTarget, ResourceKind, RiskKind,
    purge_execution, release_execution, work_at_risk,
};
use honeypot_engine::workspace::{Workspace, WorkspaceMode, WorktreeSet};
use honeypot_git::Repo;
use honeypot_store::TaskLayout;

use crate::common::{git, init_repo};

fn worktree_set<'a>(dir: &'a Path, branch: &'a str) -> WorktreeSet<'a> {
    WorktreeSet {
        dir,
        branch,
        bases: BTreeMap::new(),
    }
}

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
    let set = exec_dir.join("worktrees").join("run-1");
    // `a` is prepared fine, then the setup of `b` fails after its worktree exists.
    let repos = [repo("a", &a, None), repo("b", &b, Some("exit 3"))];
    let err = Workspace::prepare(
        WorkspaceMode::Worktree,
        &repos,
        None,
        &worktree_set(&set, "hp/t/e1"),
        &exec_dir,
    );
    assert!(err.is_err());
    for dir in [&a, &b] {
        assert!(!branches(dir).contains("hp/t/e1"), "{}", branches(dir));
        assert_eq!(worktree_count(dir), 1);
    }
    assert!(!set.join("a").exists());
    assert!(!set.join("b").exists());
    // Nothing else was there: the empty folders are gone too.
    assert!(!exec_dir.join("worktrees").exists());
}

#[test]
fn failed_worktree_add_keeps_a_branch_that_already_existed() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    init_repo(&a);
    git(&a, &["branch", "hp/t/e2"]);
    let exec_dir = tmp.path().join("exec");
    let set = exec_dir.join("worktrees").join("run-1");
    let repos = [repo("a", &a, None)];
    let err = Workspace::prepare(
        WorkspaceMode::Worktree,
        &repos,
        None,
        &worktree_set(&set, "hp/t/e2"),
        &exec_dir,
    );
    assert!(err.is_err());
    // The branch was the user's: not deleted.
    assert!(branches(&a).contains("hp/t/e2"));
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
    let set = exec_dir.join("worktrees").join("run-1");
    let repos = [repo("a", &a, None), repo("z", &missing, None)];
    let err = Workspace::prepare(
        WorkspaceMode::Worktree,
        &repos,
        None,
        &worktree_set(&set, "hp/t/e3"),
        &exec_dir,
    );
    assert!(err.is_err());
    assert!(!branches(&a).contains("hp/t/e3"));
    assert_eq!(worktree_count(&a), 1);
}

#[test]
fn discard_removes_a_prepared_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    init_repo(&a);
    let exec_dir = tmp.path().join("exec");
    let set = exec_dir.join("worktrees").join("run-1");
    let repos = [repo("a", &a, None)];
    let ws = Workspace::prepare(
        WorkspaceMode::Worktree,
        &repos,
        None,
        &worktree_set(&set, "hp/t/e4"),
        &exec_dir,
    )
    .unwrap();
    assert!(branches(&a).contains("hp/t/e4"));
    assert_eq!(worktree_count(&a), 2);
    ws.discard();
    assert!(!branches(&a).contains("hp/t/e4"));
    assert_eq!(worktree_count(&a), 1);
    assert!(!exec_dir.join("worktrees").exists());
}

#[test]
fn release_derives_the_worktrees_and_branch_from_the_task_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    init_repo(&a);
    let folder = TaskLayout::at(tmp.path().join("fix-header-456789ab"));
    let execution = ExecutionId::new();
    let name = TaskLayout::run_worktree_name(&execution);
    let set = folder.worktree(&name);
    let branch = Repo::task_branch(folder.name(), &name);
    let run_dir = folder.run_dir(&execution);
    let repos = [repo("a", &a, None)];
    Workspace::prepare(
        WorkspaceMode::Worktree,
        &repos,
        None,
        &worktree_set(&set, &branch),
        &run_dir,
    )
    .unwrap();
    std::fs::create_dir_all(folder.run_sessions(&execution).join("dev-1")).unwrap();
    let target = ReleaseTarget {
        execution: execution.clone(),
        folder: folder.clone(),
        mode: WorkspaceMode::Worktree,
        worktrees: Vec::new(),
        repos: vec![ReleaseRepo {
            name: "a".into(),
            source: a.clone(),
        }],
    };

    // Uncommitted work: the worktree and its branch stay.
    std::fs::write(set.join("a").join("new.txt"), "work").unwrap();
    let report = release_execution(&target);
    let line = |kind| report.iter().find(|r| r.kind == kind).unwrap();
    assert_eq!(
        line(ResourceKind::Worktree).reason,
        Some(KeepReason::UncommittedChanges)
    );
    assert_eq!(
        line(ResourceKind::Branch).reason,
        Some(KeepReason::WorktreeKept)
    );
    assert_eq!(line(ResourceKind::Branch).target, branch);
    assert_eq!(
        line(ResourceKind::SessionDir).outcome,
        ReleaseOutcome::Freed
    );
    assert!(set.join("a").join("new.txt").is_file());
    assert!(!folder.run_sessions(&execution).exists());

    std::fs::remove_file(set.join("a").join("new.txt")).unwrap();
    let report = release_execution(&target);
    assert!(
        report.iter().all(|r| r.outcome == ReleaseOutcome::Freed),
        "{report:?}"
    );
    assert!(!branches(&a).contains(&branch));
    assert!(!folder.worktrees().exists());
    assert_eq!(worktree_count(&a), 1);
}

#[test]
fn purge_destroys_the_work_that_was_announced() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    init_repo(&a);
    let folder = TaskLayout::at(tmp.path().join("fix-header-456789ab"));
    let execution = ExecutionId::new();
    let name = TaskLayout::run_worktree_name(&execution);
    let branch = Repo::task_branch(folder.name(), &name);
    Workspace::prepare(
        WorkspaceMode::Worktree,
        &[repo("a", &a, None)],
        None,
        &worktree_set(&folder.worktree(&name), &branch),
        &folder.run_dir(&execution),
    )
    .unwrap();
    let target = ReleaseTarget {
        execution,
        folder: folder.clone(),
        mode: WorkspaceMode::Worktree,
        worktrees: Vec::new(),
        repos: vec![ReleaseRepo {
            name: "a".into(),
            source: a.clone(),
        }],
    };
    assert!(work_at_risk(&target).is_empty());

    let worktree = folder.worktree(&name).join("a");
    std::fs::write(worktree.join("one.txt"), "committed").unwrap();
    git(&worktree, &["add", "-A"]);
    git(&worktree, &["commit", "-q", "-m", "work"]);
    std::fs::write(worktree.join("two.txt"), "not committed").unwrap();
    let risk = work_at_risk(&target);
    let found: Vec<_> = risk.iter().map(|r| (r.kind, r.count)).collect();
    assert_eq!(
        found,
        [
            (RiskKind::UncommittedFiles, Some(1)),
            (RiskKind::UnmergedCommits, Some(1)),
        ]
    );
    // The same number of files with another content is not the same work.
    std::fs::write(worktree.join("two.txt"), "changed").unwrap();
    assert_ne!(work_at_risk(&target), risk);

    let report = purge_execution(&target);
    assert!(
        report.iter().all(|r| r.outcome == ReleaseOutcome::Freed),
        "{report:?}"
    );
    assert!(!branches(&a).contains(&branch));
    assert!(!folder.worktrees().exists());
    assert_eq!(worktree_count(&a), 1);
    assert!(purge_execution(&target).is_empty());
}
