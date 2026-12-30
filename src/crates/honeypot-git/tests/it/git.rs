use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;

use honeypot_git::{GitError, Merge, Repo};
use tempfile::TempDir;

use crate::common::copy_dir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        // No housekeeping behind our back: its files vanish while a template is copied.
        .args(["-c", "maintenance.auto=false"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn init_template() -> &'static Path {
    static TEMPLATE: OnceLock<TempDir> = OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            let dir = tempfile::tempdir().expect("tempdir");
            git(dir.path(), &["init", "-q"]);
            let cfg = dir.path().join(".git/config");
            let mut text = fs::read_to_string(&cfg).expect("read config");
            text.push_str(
                "\n[user]\n\tname = Test\n\temail = test@example.com\n[core]\n\tautocrlf = false\n[commit]\n\tgpgsign = false\n",
            );
            fs::write(&cfg, text).expect("write config");
            dir
        })
        .path()
}

fn init_repo() -> TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    copy_dir(init_template(), dir.path());
    dir
}

fn write(dir: &Path, rel: &str, content: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).expect("mkdir");
    }
    fs::write(p, content).expect("write");
}

fn read(dir: &Path, rel: &str) -> String {
    fs::read_to_string(dir.join(rel)).expect("read")
}

fn committed_template() -> &'static Path {
    static TEMPLATE: OnceLock<TempDir> = OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            let dir = init_repo();
            write(dir.path(), "a.txt", "a1\n");
            write(dir.path(), "b.txt", "b1\n");
            write(dir.path(), ".gitignore", "*.log\n");
            git(dir.path(), &["add", "-A"]);
            git(dir.path(), &["commit", "-q", "-m", "init"]);
            dir
        })
        .path()
}

/// Repo with one commit: a.txt, b.txt, .gitignore (ignoring *.log).
fn committed_repo() -> TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    copy_dir(committed_template(), dir.path());
    dir
}

#[test]
fn not_a_repository() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(matches!(
        Repo::open(dir.path()),
        Err(GitError::NotARepository(_))
    ));
}

#[test]
fn committed_keeps_what_the_last_commit_holds() {
    let empty = init_repo();
    let asked = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    let unborn = Repo::open(empty.path()).expect("open");
    assert!(unborn.committed(&asked(&["a.txt"])).unwrap().is_empty());

    let dir = committed_repo();
    let p = dir.path();
    write(p, "docs/été [1].md", "one\n");
    git(p, &["add", "-A"]);
    git(p, &["commit", "-q", "-m", "docs"]);
    write(p, "docs/new.md", "new\n");
    write(p, "docs/staged.md", "staged\n");
    git(p, &["add", "docs/staged.md"]);
    let repo = Repo::open(p).expect("open");
    let held = repo
        .committed(&asked(&[
            "a.txt",
            "docs/été [1].md",
            "docs/new.md",
            "docs/staged.md",
        ]))
        .unwrap();
    assert_eq!(held, ["a.txt", "docs/été [1].md"].map(str::to_owned).into());
    assert!(repo.committed(&[]).unwrap().is_empty());
}

#[test]
fn status_summary_counts_changes() {
    let dir = committed_repo();
    let p = dir.path();
    let repo = Repo::open(p).expect("open");
    let clean = repo.status_summary().expect("status");
    assert_eq!(clean.dirty, 0);
    assert!(clean.branch.is_some());
    assert_eq!(clean.ahead, None, "no upstream");
    write(p, "a.txt", "changed\n");
    write(p, "new.txt", "new\n");
    assert_eq!(repo.status_summary().expect("status").dirty, 2);
}

#[test]
fn checkpoint_leaves_head_index_and_status_untouched() {
    let dir = committed_repo();
    let p = dir.path();
    write(p, "a.txt", "a2\n");
    write(p, "new.txt", "n\n");
    git(p, &["add", "b.txt"]);
    write(p, "b.txt", "b2\n");

    let head = git(p, &["rev-parse", "HEAD"]);
    let index_before = git(p, &["ls-files", "--stage"]);
    let status_before = git(p, &["status", "--porcelain"]);

    let repo = Repo::open(p).expect("open");
    let cp = repo
        .create_checkpoint("exec1", "step1")
        .expect("checkpoint");
    assert_eq!(cp.reference, "refs/honeypot/exec1/step1");

    assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(p, &["ls-files", "--stage"]), index_before);
    assert_eq!(git(p, &["status", "--porcelain"]), status_before);

    // The snapshot holds modified and untracked content, parented on HEAD.
    assert_eq!(git(p, &["show", &format!("{}:a.txt", cp.commit)]), "a2\n");
    assert_eq!(git(p, &["show", &format!("{}:new.txt", cp.commit)]), "n\n");
    assert_eq!(git(p, &["show", &format!("{}:b.txt", cp.commit)]), "b2\n");
    assert_eq!(
        git(p, &["rev-parse", &format!("{}^", cp.commit)]).trim(),
        head.trim()
    );
}

#[test]
fn list_and_delete_checkpoints() {
    let dir = committed_repo();
    let repo = Repo::open(dir.path()).expect("open");
    repo.create_checkpoint("e1", "s1").expect("cp");
    repo.create_checkpoint("e1", "s2").expect("cp");
    repo.create_checkpoint("e2", "s1").expect("cp");

    let list = repo.list_checkpoints("e1").expect("list");
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|c| c.execution == "e1"));
    let mut steps: Vec<_> = list.iter().map(|c| c.step.as_str()).collect();
    steps.sort();
    assert_eq!(steps, ["s1", "s2"]);

    assert_eq!(repo.delete_checkpoints("e1").expect("delete"), 2);
    assert!(repo.list_checkpoints("e1").expect("list").is_empty());
    assert_eq!(repo.list_checkpoints("e2").expect("list").len(), 1);
    assert_eq!(repo.delete_checkpoints("e1").expect("delete"), 0);
}

#[test]
fn invalid_names_are_rejected() {
    let dir = committed_repo();
    let repo = Repo::open(dir.path()).expect("open");
    for bad in ["", "a/b", "..x", "a b", ".hidden", "x.lock"] {
        assert!(matches!(
            repo.create_checkpoint(bad, "s"),
            Err(GitError::InvalidName(_))
        ));
    }
}

#[test]
fn checkpoint_on_empty_repository() {
    let dir = init_repo();
    let p = dir.path();
    write(p, "x.txt", "x\n");
    let repo = Repo::open(p).expect("open");
    assert_eq!(repo.head().expect("head"), None);
    let cp = repo.create_checkpoint("e", "s").expect("checkpoint");
    assert_eq!(git(p, &["show", &format!("{}:x.txt", cp.commit)]), "x\n");
    assert_eq!(repo.head().expect("head"), None);

    // Restore also works without any commit.
    write(p, "x.txt", "changed\n");
    write(p, "y.txt", "y\n");
    repo.restore_checkpoint("e", "s").expect("restore");
    assert_eq!(read(p, "x.txt"), "x\n");
    assert!(!p.join("y.txt").exists());
}

#[test]
fn restore_brings_back_files_removes_new_and_keeps_ignored() {
    let dir = committed_repo();
    let p = dir.path();
    write(p, "a.txt", "a-checkpoint\n");
    write(p, "sub/deep.txt", "deep\n");
    let repo = Repo::open(p).expect("open");
    repo.create_checkpoint("e", "s1").expect("cp");
    let head = git(p, &["rev-parse", "HEAD"]);

    // Work continues after the checkpoint.
    write(p, "a.txt", "a-later\n");
    fs::remove_file(p.join("b.txt")).expect("rm");
    fs::remove_dir_all(p.join("sub")).expect("rm");
    write(p, "created-later.txt", "x\n");
    write(p, "newdir/f.txt", "x\n");
    write(p, "debug.log", "ignored\n");

    let safety = repo.restore_checkpoint("e", "s1").expect("restore");
    assert!(safety.starts_with("refs/honeypot/e/safety-"));

    assert_eq!(read(p, "a.txt"), "a-checkpoint\n");
    assert_eq!(read(p, "b.txt"), "b1\n");
    assert_eq!(read(p, "sub/deep.txt"), "deep\n");
    assert!(!p.join("created-later.txt").exists());
    assert!(!p.join("newdir").exists());
    assert_eq!(read(p, "debug.log"), "ignored\n");
    assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
}

#[test]
fn safety_checkpoint_allows_undo() {
    let dir = committed_repo();
    let p = dir.path();
    let repo = Repo::open(p).expect("open");
    repo.create_checkpoint("e", "s1").expect("cp");

    write(p, "a.txt", "precious\n");
    write(p, "precious-new.txt", "keep me\n");
    let safety = repo.restore_checkpoint("e", "s1").expect("restore");
    assert_eq!(read(p, "a.txt"), "a1\n");
    assert!(!p.join("precious-new.txt").exists());

    let safety_step = safety.rsplit('/').next().expect("step");
    repo.restore_checkpoint("e", safety_step).expect("undo");
    assert_eq!(read(p, "a.txt"), "precious\n");
    assert_eq!(read(p, "precious-new.txt"), "keep me\n");

    let list = repo.list_checkpoints("e").expect("list");
    assert!(list.iter().filter(|c| c.is_safety()).count() >= 2);
}

#[test]
fn restore_unknown_checkpoint_fails() {
    let dir = committed_repo();
    let repo = Repo::open(dir.path()).expect("open");
    assert!(matches!(
        repo.restore_checkpoint("e", "nope"),
        Err(GitError::CheckpointNotFound(_))
    ));
}

#[test]
fn task_branch_cleans_each_component() {
    assert_eq!(
        Repo::task_branch("fix-header-456789ab", "run-456789ab"),
        "hp/fix-header-456789ab/run-456789ab"
    );
    assert_eq!(Repo::task_branch("../a b", "x/y.lock"), "hp/a-b/x-y-lock");
    assert_eq!(Repo::task_branch("", "--"), "hp/run/run");
}

#[test]
fn worktree_create_list_remove() {
    let dir = committed_repo();
    let repo = Repo::open(dir.path()).expect("open");
    let wt_parent = tempfile::tempdir().expect("tempdir");
    let wt_dir = wt_parent.path().join("wt-one");
    let branch = Repo::task_branch("My Task!", "run-1");
    assert_eq!(branch, "hp/My-Task/run-1");

    repo.create_worktree(&wt_dir, &branch, "HEAD").expect("add");
    assert!(wt_dir.join("a.txt").exists());

    let list = repo.list_worktrees().expect("list");
    assert_eq!(list.len(), 2);
    assert!(
        list.iter()
            .any(|w| w.branch.as_deref() == Some("hp/My-Task/run-1"))
    );

    // The worktree is itself a usable repo.
    let wt_repo = Repo::open(&wt_dir).expect("open worktree");
    write(&wt_dir, "w.txt", "w\n");
    wt_repo.create_checkpoint("e", "s").expect("checkpoint");

    repo.remove_worktree(&wt_dir, true).expect("remove");
    assert!(!wt_dir.exists());
    assert_eq!(repo.list_worktrees().expect("list").len(), 1);
    repo.delete_branch(&branch).expect("delete branch");
}

#[test]
fn ancestry_and_uncommitted_changes() {
    let dir = committed_repo();
    let repo = Repo::open(dir.path()).expect("open");
    assert!(!repo.has_uncommitted_changes().expect("status"));
    write(dir.path(), "ignored.log", "x\n");
    assert!(!repo.has_uncommitted_changes().expect("status"));
    write(dir.path(), "new.txt", "n\n");
    assert!(repo.has_uncommitted_changes().expect("status"));
    git(dir.path(), &["checkout", "-q", "-b", "side"]);
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "side"]);
    assert!(repo.is_ancestor("HEAD~1", "side").expect("ancestor"));
    assert!(!repo.is_ancestor("side", "HEAD~1").expect("ancestor"));
    assert!(repo.is_ancestor("nope", "side").is_err());
}

#[test]
fn a_merge_is_complete_or_not_done() {
    let dir = committed_repo();
    let p = dir.path();
    let repo = Repo::open(p).expect("open");
    let commit = |file: &str, text: &str| {
        write(p, file, text);
        git(p, &["add", "-A"]);
        git(p, &["commit", "-q", "-m", file]);
    };
    git(p, &["checkout", "-q", "-b", "side"]);
    commit("side.txt", "side\n");
    git(p, &["checkout", "-q", "-"]);
    commit("main.txt", "main\n");
    assert_eq!(repo.missing_commits("side").unwrap(), 1);
    let merged = repo.merge("side").unwrap();
    let head = repo.head().unwrap().unwrap();
    assert_eq!(
        merged,
        Merge::Merged {
            commit: head.clone()
        }
    );
    assert_eq!(read(p, "side.txt"), "side\n");
    assert_eq!(repo.missing_commits("side").unwrap(), 0);
    assert_eq!(repo.merge("side").unwrap(), Merge::UpToDate);

    git(p, &["checkout", "-q", "side"]);
    commit("a.txt", "theirs\n");
    git(p, &["checkout", "-q", "-"]);
    commit("a.txt", "ours\n");
    let head = repo.head().unwrap();
    let conflict = Merge::Conflict {
        files: vec!["a.txt".into()],
    };
    assert_eq!(repo.merge("side").unwrap(), conflict);
    assert_eq!(repo.head().unwrap(), head);
    assert_eq!(read(p, "a.txt"), "ours\n");
    assert!(!repo.has_uncommitted_changes().unwrap());
    assert!(repo.merge("nowhere").is_err());
}

#[test]
fn diff_includes_untracked_and_leaves_repo_untouched() {
    let dir = committed_repo();
    let p = dir.path();
    let repo = Repo::open(p).expect("open");
    write(p, "a.txt", "a-changed\n");
    write(p, "untracked.txt", "fresh\n");
    write(p, "ignored.log", "nope\n");
    let status_before = git(p, &["status", "--porcelain"]);

    let diff = repo.diff("HEAD").expect("diff");
    assert!(diff.contains("diff --git a/a.txt b/a.txt"));
    assert!(diff.contains("+a-changed"));
    assert!(diff.contains("diff --git a/untracked.txt b/untracked.txt"));
    assert!(diff.contains("+fresh"));
    assert!(!diff.contains("ignored.log"));
    assert_eq!(git(p, &["status", "--porcelain"]), status_before);
}

#[test]
fn unmerged_commits_are_those_no_other_branch_holds() {
    let dir = committed_repo();
    let repo = Repo::open(dir.path()).unwrap();
    git(dir.path(), &["branch", "hp/t/a"]);
    assert_eq!(repo.unmerged_commits("hp/t/a", "hp/t/*").unwrap(), 0);

    git(dir.path(), &["checkout", "-q", "hp/t/a"]);
    let before = repo.working_tree_id().unwrap();
    write(dir.path(), "new.txt", "work");
    assert_ne!(repo.working_tree_id().unwrap(), before);
    git(dir.path(), &["add", "-A"]);
    git(dir.path(), &["commit", "-q", "-m", "work"]);
    // A sibling branch of the same task goes away too: it does not save the commit.
    git(dir.path(), &["branch", "hp/t/b"]);
    git(dir.path(), &["checkout", "-q", "-"]);
    assert_eq!(repo.unmerged_commits("hp/t/a", "hp/t/*").unwrap(), 1);

    git(dir.path(), &["branch", "mine", "hp/t/a"]);
    assert_eq!(repo.unmerged_commits("hp/t/a", "hp/t/*").unwrap(), 0);
}
