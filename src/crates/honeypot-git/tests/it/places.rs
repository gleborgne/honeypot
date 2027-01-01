//! The places of a task: their state, their files, and the actions on them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use honeypot_git::{ActionError, Change, Merge, Repo};
use tempfile::TempDir;

use crate::common::{copy_dir, relocate_file};

pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn write(dir: &Path, rel: &str, content: &str) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    fs::write(path, content).expect("write");
}

pub(crate) fn commit(dir: &Path, rel: &str, content: &str, title: &str) {
    write(dir, rel, content);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", title]);
}

fn without_remote_template() -> &'static Path {
    static TEMPLATE: OnceLock<TempDir> = OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            let dir = tempfile::tempdir().expect("tempdir");
            let main = dir.path().join("main");
            let topic = dir.path().join("topic");
            fs::create_dir_all(&main).expect("mkdir");
            git(&main, &["init", "-q", "-b", "main"]);
            let cfg = main.join(".git/config");
            let mut text = fs::read_to_string(&cfg).expect("read config");
            text.push_str(
                "\n[user]\n\tname = Test\n\temail = test@example.com\n[core]\n\tautocrlf = false\n[commit]\n\tgpgsign = false\n",
            );
            fs::write(&cfg, text).expect("write config");
            write(&main, ".gitignore", "*.log\ntarget/\n");
            write(&main, "src/old.txt", "a\nb\nc\nd\ne\nf\n");
            commit(&main, "a.txt", "one\ntwo\n", "initial");
            let path = topic.to_string_lossy().into_owned();
            git(&main, &["worktree", "add", "-q", "-b", "hp/topic", &path]);
            dir
        })
        .path()
}

fn with_remote_template() -> &'static Path {
    static TEMPLATE: OnceLock<TempDir> = OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            let base = without_remote_template();
            let dir = tempfile::tempdir().expect("tempdir");
            copy_dir(base, dir.path());
            let main = dir.path().join("main");
            let topic = dir.path().join("topic");
            relocate_file(&topic.join(".git"), base, dir.path());
            relocate_file(&main.join(".git/worktrees/topic/gitdir"), base, dir.path());
            let bare = dir.path().join("remote");
            git(dir.path(), &["init", "-q", "--bare", "remote"]);
            let url = bare.to_string_lossy().into_owned();
            git(&main, &["remote", "add", "origin", &url]);
            git(&main, &["push", "-q", "origin", "main"]);
            dir
        })
        .path()
}

/// A bare remote, its clone on `main` with one pushed commit, and a worktree on `topic`.
pub(crate) struct Lab {
    pub dir: TempDir,
    pub main: PathBuf,
    pub topic: PathBuf,
}

impl Lab {
    pub fn new() -> Self {
        let tpl = with_remote_template();
        let dir = tempfile::tempdir().expect("tempdir");
        copy_dir(tpl, dir.path());
        let main = dir.path().join("main");
        let topic = dir.path().join("topic");
        relocate_file(&topic.join(".git"), tpl, dir.path());
        relocate_file(&main.join(".git/worktrees/topic/gitdir"), tpl, dir.path());
        relocate_file(&main.join(".git/config"), tpl, dir.path());
        Self { dir, main, topic }
    }

    pub fn without_remote() -> Self {
        let tpl = without_remote_template();
        let dir = tempfile::tempdir().expect("tempdir");
        copy_dir(tpl, dir.path());
        let main = dir.path().join("main");
        let topic = dir.path().join("topic");
        relocate_file(&topic.join(".git"), tpl, dir.path());
        relocate_file(&main.join(".git/worktrees/topic/gitdir"), tpl, dir.path());
        Self { dir, main, topic }
    }

    fn main(&self) -> Repo {
        Repo::open(&self.main).expect("a repository")
    }

    fn topic(&self) -> Repo {
        Repo::open(&self.topic).expect("a repository")
    }

    fn remote(&self) -> PathBuf {
        self.dir.path().join("remote")
    }
}

#[test]
fn state_of_a_branch_with_a_remote() {
    let lab = Lab::new();
    commit(&lab.topic, "b.txt", "b\n", "first");
    lab.topic().push_branch().unwrap();
    commit(&lab.topic, "c.txt", "c\n", "second");
    commit(&lab.main, "m.txt", "m\n", "elsewhere");

    let state = lab.topic().work_state().unwrap();
    assert_eq!(state.branch.as_deref(), Some("hp/topic"));
    assert_eq!(state.main.as_deref(), Some("main"));
    assert!(state.has_remote);
    assert_eq!((state.unpushed, state.pushed), (1, 1));
    assert_eq!((state.to_merge, state.behind_main), (2, 1));
    let commits: Vec<(&str, bool)> = state
        .commits
        .iter()
        .map(|c| (c.title.as_str(), c.pushed))
        .collect();
    assert_eq!(commits, [("second", false), ("first", true)]);
    assert_eq!(state.commits[0].author, "Test");
    assert!(state.commits[0].id.starts_with(&state.commits[0].short));
    assert!(state.commits[0].at > 0);
    assert!(state.files.is_empty());

    // On main: what is not pushed.
    let state = lab.main().work_state().unwrap();
    assert_eq!((state.unpushed, state.to_merge), (1, 0));
    assert_eq!(state.commits[0].title, "elsewhere");
}

#[test]
fn state_without_remote_detached_and_unborn() {
    let lab = Lab::without_remote();
    commit(&lab.topic, "b.txt", "b\n", "first");
    let state = lab.topic().work_state().unwrap();
    assert!(!state.has_remote);
    assert_eq!((state.unpushed, state.pushed, state.to_merge), (1, 0, 1));
    let state = lab.main().work_state().unwrap();
    assert_eq!((state.unpushed, state.commits.len()), (0, 0));

    git(&lab.topic, &["checkout", "-q", "--detach"]);
    let state = lab.topic().work_state().unwrap();
    assert_eq!(state.branch, None);
    assert_eq!(state.to_merge, 1);

    let empty = tempfile::tempdir().unwrap();
    git(empty.path(), &["init", "-q", "-b", "trunk"]);
    write(empty.path(), "new.txt", "1\n2\n3");
    let repo = Repo::open(empty.path()).unwrap();
    let state = repo.work_state().unwrap();
    assert_eq!(state.branch.as_deref(), Some("trunk"));
    assert_eq!(state.main, None);
    assert_eq!(state.files[0].added, 3);
    assert!(repo.file_diff("new.txt").unwrap().contains("+3"));
}

#[test]
fn main_is_the_default_branch_of_the_remote() {
    let lab = Lab::new();
    git(&lab.main, &["push", "-q", "origin", "main:develop"]);
    git(&lab.main, &["remote", "set-head", "origin", "develop"]);
    let state = lab.topic().work_state().unwrap();
    assert_eq!(state.main.as_deref(), Some("develop"));
    // Known from the remote only: the merge creates the local branch, and no directory moves.
    commit(&lab.topic, "b.txt", "b\n", "first");
    let head = git(&lab.topic, &["rev-parse", "HEAD"]);
    let merged = lab.topic().merge_into_main().unwrap();
    assert_eq!(
        merged,
        Merge::Merged {
            commit: head.clone()
        }
    );
    assert_eq!(git(&lab.main, &["rev-parse", "develop"]), head);
    assert!(!lab.main.join("b.txt").exists());
}

#[test]
fn every_kind_of_change_is_counted() {
    let lab = Lab::new();
    write(&lab.topic, "a.txt", "one\nTWO\nthree\n");
    write(&lab.topic, "new dir/né.txt", "x\ny\n");
    write(&lab.topic, "noise.log", "ignored\n");
    fs::write(lab.topic.join("logo.png"), [0u8, 1, 2]).unwrap();
    fs::remove_file(lab.topic.join(".gitignore")).unwrap();
    write(&lab.topic, ".gitignore", "*.log\n");
    git(&lab.topic, &["mv", "src/old.txt", "src/new.txt"]);
    let state = lab.topic().work_state().unwrap();
    let files: Vec<(&str, Change, u32, u32)> = state
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.change, f.added, f.removed))
        .collect();
    assert_eq!(
        files,
        [
            (".gitignore", Change::Modified, 0, 1),
            ("a.txt", Change::Modified, 2, 1),
            ("logo.png", Change::Added, 0, 0),
            ("new dir/né.txt", Change::Added, 2, 0),
            ("src/new.txt", Change::Renamed, 0, 0),
        ]
    );
}

#[test]
fn files_ignored_found_and_compared() {
    let lab = Lab::new();
    commit(&lab.topic, "src/Panel.rs", "fn a() {}\n", "panel");
    write(&lab.topic, "src/Panel.rs", "fn a() {}\nfn b() {}\n");
    write(&lab.topic, "src/draft.rs", "draft\n");
    write(&lab.topic, "target/panel.log", "x\n");
    fs::remove_file(lab.topic.join("a.txt")).unwrap();
    let repo = lab.topic();
    let index = git(&lab.topic, &["status", "--porcelain"]);

    let asked = ["src", "target", "src/draft.rs", "x.log"].map(str::to_owned);
    let ignored = repo.ignored(&asked).unwrap();
    assert_eq!(ignored.len(), 2);
    assert!(ignored.contains("target") && ignored.contains("x.log"));

    assert_eq!(repo.find_files("PANEL", 200).unwrap(), ["src/Panel.rs"]);
    assert_eq!(repo.find_files("src/", 2).unwrap().len(), 2);
    assert!(repo.find_files("a.txt", 200).unwrap().is_empty(), "deleted");

    // The commit of the branch and what is not committed.
    let diff = repo.file_diff("src/Panel.rs").unwrap();
    assert!(
        diff.contains("+fn a() {}") && diff.contains("+fn b() {}"),
        "{diff}"
    );
    assert!(!diff.contains("draft"));
    assert!(repo.file_diff("src/draft.rs").unwrap().contains("+draft"));
    assert!(repo.file_diff("a.txt").unwrap().contains("-one"));
    assert!(repo.file_diff("target/panel.log").unwrap().is_empty());
    assert!(repo.file_diff("nowhere.txt").unwrap().is_empty());
    assert!(repo.file_diff("*.rs").unwrap().is_empty(), "not a pattern");
    assert_eq!(git(&lab.topic, &["status", "--porcelain"]), index);

    // On main: against the last commit.
    write(&lab.main, "a.txt", "one\ntwo\nthree\n");
    assert!(lab.main().file_diff("a.txt").unwrap().contains("+three"));
}

#[test]
fn commit_takes_everything_with_the_human_identity() {
    let lab = Lab::new();
    let repo = lab.topic();
    assert!(matches!(
        repo.commit_all("x"),
        Err(ActionError::NothingToCommit)
    ));
    write(&lab.topic, "a.txt", "changed\n");
    write(&lab.topic, "new.txt", "new\n");
    assert!(matches!(
        repo.commit_all(" \n"),
        Err(ActionError::EmptyMessage)
    ));
    git(&lab.main, &["config", "user.name", ""]);
    assert!(matches!(repo.commit_all("x"), Err(ActionError::NoIdentity)));
    git(&lab.main, &["config", "user.name", "Test"]);

    repo.commit_all("Été: \"quoted\"\n\nBody").unwrap();
    assert!(!repo.has_uncommitted_changes().unwrap());
    let log = git(&lab.topic, &["log", "-1", "--format=%an|%ae|%s|%b"]);
    assert_eq!(log, "Test|test@example.com|Été: \"quoted\"|Body");
}

#[test]
fn a_hook_can_refuse_a_commit() {
    let lab = Lab::new();
    let hook = lab.main.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\necho not today >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    write(&lab.topic, "new.txt", "new\n");
    match lab.topic().commit_all("x") {
        Err(ActionError::CommitRefused(why)) => assert_eq!(why, "not today"),
        other => panic!("{other:?}"),
    }
    assert!(lab.topic.join("new.txt").exists());
}

#[test]
fn push_never_forces() {
    let lab = Lab::new();
    commit(&lab.topic, "b.txt", "b\n", "first");
    lab.topic().push_branch().unwrap();
    let pushed = git(&lab.remote(), &["rev-parse", "hp/topic"]);
    let upstream = ["rev-parse", "--abbrev-ref", "@{upstream}"];
    assert_eq!(git(&lab.topic, &upstream), "origin/hp/topic");

    git(&lab.topic, &["commit", "-q", "--amend", "-m", "rewritten"]);
    match lab.topic().push_branch() {
        Err(ActionError::PushRejected(why)) => assert!(why.contains("rejected"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(git(&lab.remote(), &["rev-parse", "hp/topic"]), pushed);

    git(
        &lab.main,
        &["remote", "set-url", "origin", "Z:/nowhere/at/all"],
    );
    let result = lab.topic().push_branch();
    assert!(
        matches!(result, Err(ActionError::PushFailed(_))),
        "{result:?}"
    );
    git(&lab.topic, &["checkout", "-q", "--detach"]);
    let result = lab.topic().push_branch();
    assert!(matches!(result, Err(ActionError::DetachedHead)));
    let result = Lab::without_remote().topic().push_branch();
    assert!(matches!(result, Err(ActionError::NoRemote)));
}

#[test]
fn merge_where_main_is_checked_out() {
    let lab = Lab::new();
    commit(&lab.topic, "b.txt", "b\n", "first");
    commit(&lab.main, "m.txt", "m\n", "elsewhere");
    assert!(matches!(
        lab.main().merge_into_main(),
        Err(ActionError::OnMain)
    ));

    write(&lab.topic, "draft.txt", "x\n");
    let result = lab.topic().merge_into_main();
    assert!(matches!(result, Err(ActionError::UncommittedChanges)));
    fs::remove_file(lab.topic.join("draft.txt")).unwrap();
    write(&lab.main, "draft.txt", "x\n");
    let result = lab.topic().merge_into_main();
    assert!(
        matches!(result, Err(ActionError::TargetDirty(_))),
        "{result:?}"
    );
    fs::remove_file(lab.main.join("draft.txt")).unwrap();

    let result = lab.topic().merge_into_main().unwrap();
    assert!(matches!(result, Merge::Merged { .. }));
    assert!(lab.main.join("b.txt").exists() && lab.main.join("m.txt").exists());
    assert_eq!(lab.topic().merge_into_main().unwrap(), Merge::UpToDate);
    let state = lab.topic().work_state().unwrap();
    assert_eq!((state.to_merge, state.behind_main), (0, 2));
}

#[test]
fn merge_without_touching_any_directory() {
    let lab = Lab::new();
    git(&lab.main, &["checkout", "-q", "-b", "other"]);
    write(&lab.main, "draft.txt", "in progress\n");
    // Fast-forward.
    commit(&lab.topic, "b.txt", "b\n", "first");
    let head = git(&lab.topic, &["rev-parse", "HEAD"]);
    let merged = lab.topic().merge_into_main().unwrap();
    assert_eq!(merged, Merge::Merged { commit: head });
    assert_eq!(lab.topic().merge_into_main().unwrap(), Merge::UpToDate);

    // A real merge: main moved on its own.
    git(&lab.main, &["stash", "-q", "-u"]);
    git(&lab.main, &["checkout", "-q", "main"]);
    commit(&lab.main, "m.txt", "m\n", "elsewhere");
    let before = git(&lab.main, &["rev-parse", "HEAD"]);
    git(&lab.main, &["checkout", "-q", "other"]);
    commit(&lab.topic, "c.txt", "c\n", "second");
    let Merge::Merged { commit: id } = lab.topic().merge_into_main().unwrap() else {
        panic!("not merged")
    };
    assert_eq!(git(&lab.main, &["rev-parse", "main"]), id);
    assert_eq!(git(&lab.main, &["rev-parse", "main^1"]), before);
    let files = git(&lab.main, &["ls-tree", "--name-only", "main"]);
    for name in ["b.txt", "c.txt", "m.txt"] {
        assert!(files.lines().any(|f| f == name), "{files}");
    }
    assert_eq!(git(&lab.main, &["branch", "--show-current"]), "other");
    assert!(git(&lab.main, &["status", "--porcelain"]).is_empty());
}

#[test]
fn a_conflict_changes_nothing() {
    for checked_out in [true, false] {
        let lab = Lab::new();
        commit(&lab.main, "a.txt", "main side\n", "main side");
        let before = git(&lab.main, &["rev-parse", "main"]);
        if !checked_out {
            git(&lab.main, &["checkout", "-q", "-b", "other"]);
        }
        commit(&lab.topic, "a.txt", "topic side\n", "topic side");
        let result = lab.topic().merge_into_main().unwrap();
        let files = vec!["a.txt".to_owned()];
        assert_eq!(result, Merge::Conflict { files });
        assert_eq!(git(&lab.main, &["rev-parse", "main"]), before);
        assert!(git(&lab.main, &["status", "--porcelain"]).is_empty());
        assert!(git(&lab.topic, &["status", "--porcelain"]).is_empty());
    }
}

#[test]
fn unresolved_conflicts_are_not_committed() {
    let lab = Lab::new();
    commit(&lab.main, "a.txt", "main side\n", "main side");
    commit(&lab.topic, "a.txt", "topic side\n", "topic side");
    let out = Command::new("git")
        .arg("-C")
        .arg(&lab.topic)
        .args(["merge", "main"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let state = lab.topic().work_state().unwrap();
    assert_eq!(state.files[0].change, Change::Conflicted);
    let result = lab.topic().commit_all("x");
    assert!(matches!(result, Err(ActionError::ConflictedFiles(f)) if f == ["a.txt"]));
}
