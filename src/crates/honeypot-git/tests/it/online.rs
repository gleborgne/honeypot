//! Two copies of one online repository: what each one has that it does not.

#![allow(clippy::unwrap_used)] // The helpers are outside the test functions, where clippy.toml does not reach.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use honeypot_git::{ActionError, Branch, LocalCopy, Online, Repo};
use tempfile::TempDir;

use crate::common::{copy_dir, relocate_file};

const LIMIT: Duration = Duration::from_secs(30);

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        // No housekeeping behind our back: its files vanish while a template is copied.
        .args(["-c", "maintenance.auto=false"])
        .args(args)
        .output();
    let out = out.expect("git runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?} failed: {said}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit(dir: &Path, title: &str) -> String {
    git(dir, &["commit", "-q", "--allow-empty", "-m", title]);
    git(dir, &["rev-parse", "HEAD"])
}

fn online_template() -> &'static Path {
    static TEMPLATE: OnceLock<TempDir> = OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            let dir = tempfile::tempdir().expect("tempdir");
            let root = dir.path();
            git(root, &["init", "-q", "--bare", "-b", "main", "online"]);
            let copy = |name: &str| {
                git(root, &["clone", "-q", "online", name]);
                let copy = root.join(name);
                let cfg = copy.join(".git/config");
                let mut text = fs::read_to_string(&cfg).expect("read config");
                text.push_str("\n[user]\n\tname = Test\n\temail = test@example.com\n");
                fs::write(&cfg, text).expect("write config");
                copy
            };
            let here = copy("here");
            git(&here, &["checkout", "-q", "-B", "main"]);
            commit(&here, "one");
            git(&here, &["push", "-q", "-u", "origin", "main"]);
            let _there = copy("there");
            dir
        })
        .path()
}

/// An online repository with one commit on `main`, and its copies `here` and `there`.
struct Lab {
    dir: TempDir,
    here: PathBuf,
    there: PathBuf,
}

impl Lab {
    fn new() -> Self {
        let tpl = online_template();
        let dir = tempfile::tempdir().expect("tempdir");
        copy_dir(tpl, dir.path());
        let here = dir.path().join("here");
        let there = dir.path().join("there");
        relocate_file(&here.join(".git/config"), tpl, dir.path());
        relocate_file(&there.join(".git/config"), tpl, dir.path());
        Self { dir, here, there }
    }
}

fn compare(dir: &Path) -> LocalCopy {
    let repo = Repo::open(dir).unwrap();
    let asked = repo.ask_online(LIMIT).unwrap();
    repo.compare_online(asked).unwrap()
}

fn branch<'a>(copy: &'a LocalCopy, name: &str) -> &'a Branch {
    let found = copy.branches.iter().find(|b| b.name == name);
    found.unwrap_or_else(|| panic!("no {name} in {:?}", copy.branches))
}

fn titles(branch: &Branch) -> Vec<&str> {
    branch.only_here.iter().map(|c| c.title.as_str()).collect()
}

#[test]
fn commits_that_are_not_online_are_listed_and_the_files_counted() {
    let lab = Lab::new();
    let clean = compare(&lab.here);
    assert_eq!(clean.online, Online::Reached);
    assert_eq!(clean.main.as_deref(), Some("main"));
    let main = branch(&clean, "main");
    assert_eq!((main.ahead, main.behind, &main.local), (0, 0, &None));

    commit(&lab.here, "two");
    let last = commit(&lab.here, "three");
    fs::write(lab.here.join("a.txt"), "a").unwrap();
    let copy = compare(&lab.here);
    let main = branch(&copy, "main");
    assert_eq!(titles(main), ["three", "two"]);
    assert_eq!((main.ahead, main.behind), (2, 0));
    assert_eq!(copy.changed_files, 1);
    assert_eq!(copy.head.as_ref().unwrap().id, last);
    let online = main.online.as_ref().unwrap().commit.as_ref().unwrap();
    assert_eq!(online.title, "one");
}

#[test]
fn a_branch_that_exists_only_here_says_what_no_online_branch_has() {
    let lab = Lab::new();
    git(&lab.here, &["checkout", "-q", "-b", "mine"]);
    commit(&lab.here, "two");
    let copy = compare(&lab.here);
    let names: Vec<&str> = copy.branches.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["main", "mine"], "the main one first");
    let mine = branch(&copy, "mine");
    assert_eq!(mine.online, None);
    assert_eq!((titles(mine), mine.ahead), (vec!["two"], 1));
}

#[test]
fn a_named_branch_is_sent_from_another_one_and_brought_on_the_other_copy() {
    let lab = Lab::new();
    git(&lab.here, &["checkout", "-q", "-b", "mine"]);
    let tip = commit(&lab.here, "two");
    git(&lab.here, &["checkout", "-q", "main"]);
    let here = Repo::open(&lab.here).unwrap();
    let there = Repo::open(&lab.there).unwrap();
    assert!(there.resolve(&tip).unwrap().is_none());
    assert!(here.push_named("mine", &tip).unwrap());
    assert!(
        !here.push_named("main", &tip).unwrap(),
        "not of this branch"
    );
    let upstream = git(&lab.here, &["rev-parse", "--abbrev-ref", "mine@{upstream}"]);
    assert_eq!(upstream, "origin/mine");
    let before = git(&lab.there, &["status", "--porcelain=v2", "--branch"]);
    assert!(there.bring("mine", &tip).unwrap());
    assert!(there.resolve(&tip).unwrap().is_some());
    let after = git(&lab.there, &["status", "--porcelain=v2", "--branch"]);
    assert_eq!(before, after, "nothing moved in the copy");

    let old = git(&lab.there, &["rev-parse", "HEAD"]);
    assert_eq!(here.missing_from(&old, &tip).unwrap(), Some(1));
    assert_eq!(here.missing_from(&"a".repeat(40), &tip).unwrap(), None);
}

#[test]
fn a_branch_that_both_sides_moved_is_not_sent() {
    let lab = Lab::new();
    commit(&lab.there, "theirs");
    git(&lab.there, &["push", "-q", "origin", "main"]);
    commit(&lab.here, "mine");
    let copy = compare(&lab.here);
    let main = branch(&copy, "main");
    assert_eq!((main.ahead, main.behind), (1, 1));
    let tip = git(&lab.here, &["rev-parse", "main"]);
    let refused = Repo::open(&lab.here).unwrap().push_named("main", &tip);
    let rejected = matches!(refused, Err(ActionError::PushRejected(_)));
    assert!(rejected, "{refused:?}");
}

#[test]
fn a_branch_removed_online_is_no_longer_offered() {
    let lab = Lab::new();
    git(&lab.there, &["push", "-q", "origin", "main:over"]);
    let copy = compare(&lab.here);
    let over = branch(&copy, "over");
    assert!(over.online.as_ref().unwrap().commit.is_some());
    git(&lab.there, &["push", "-q", "origin", ":over"]);
    let copy = compare(&lab.here);
    assert!(copy.branches.iter().all(|b| b.name != "over"));
    // A commit nobody has.
    let gone = Repo::open(&lab.here).unwrap();
    let gone = gone.bring("over", &"b".repeat(40));
    assert!(matches!(gone, Err(ActionError::FetchFailed(_))), "{gone:?}");
}

#[test]
fn without_an_online_repository_or_without_an_answer_the_copy_is_still_told() {
    let lab = Lab::new();
    let away = lab.dir.path().join("away");
    fs::rename(lab.dir.path().join("online"), &away).unwrap();
    commit(&lab.here, "two");
    let copy = compare(&lab.here);
    assert!(matches!(&copy.online, Online::Refused(why) if !why.is_empty()));
    assert_eq!(titles(branch(&copy, "main")), ["two"]);

    git(&lab.here, &["remote", "remove", "origin"]);
    let copy = compare(&lab.here);
    assert_eq!(copy.online, Online::NoRemote);
    assert_eq!(branch(&copy, "main").ahead, 0, "nothing to compare with");
    assert_eq!(Repo::open(&lab.here).unwrap().online_url().unwrap(), None);
}

#[test]
fn a_repository_without_a_commit_is_read_too() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    let copy = compare(dir.path());
    assert_eq!((copy.head, copy.branches.len()), (None, 0));
}

#[test]
fn a_branch_merged_in_another_online_branch_is_held() {
    let lab = Lab::new();
    git(&lab.here, &["checkout", "-q", "-b", "run"]);
    commit(&lab.here, "two");
    let repo = Repo::open(&lab.here).unwrap();
    assert!(!repo.is_held_online("run").unwrap());
    git(&lab.here, &["push", "-q", "origin", "run"]);
    assert!(
        !repo.is_held_online("run").unwrap(),
        "only sent, not merged"
    );
    git(&lab.here, &["push", "-q", "origin", "run:next"]);
    assert!(repo.is_held_online("run").unwrap());
}
