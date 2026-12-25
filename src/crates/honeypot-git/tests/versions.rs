//! Two versions of a file: a merge that stops, and what is kept.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use honeypot_git::{Keep, Merge, Repo, has_marks};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit(dir: &Path, files: &[(&str, Option<&str>)]) {
    for (name, text) in files {
        match text {
            Some(text) => fs::write(dir.join(name), text).expect("write"),
            None => fs::remove_file(dir.join(name)).expect("remove"),
        }
    }
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "x"]);
}

/// `main` and `side` both changed `a.txt`; `side` deleted `gone.txt`, which `main` changed.
fn lab() -> (TempDir, PathBuf, Repo) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().to_path_buf();
    git(&dir, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "T"),
        ("user.email", "t@example.com"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
    ] {
        git(&dir, &["config", key, value]);
    }
    let first = [("a.txt", Some("1\n2\n3\n")), ("gone.txt", Some("x\n"))];
    commit(&dir, &first);
    git(&dir, &["checkout", "-q", "-b", "side"]);
    commit(&dir, &[("a.txt", Some("1\nside\n3\n")), ("gone.txt", None)]);
    git(&dir, &["checkout", "-q", "main"]);
    let main = [("a.txt", Some("1\nmain\n3\n")), ("gone.txt", Some("y\n"))];
    commit(&dir, &main);
    let repo = Repo::open(&dir).expect("open");
    (tmp, dir, repo)
}

fn keep(of: &[(&str, Keep)]) -> BTreeMap<String, Keep> {
    of.iter()
        .map(|(path, keep)| ((*path).to_owned(), keep.clone()))
        .collect()
}

#[test]
fn a_choice_that_misses_a_file_changes_nothing() {
    let (_tmp, dir, repo) = lab();
    let head = repo.head().unwrap();
    let merge = repo.merge_keeping("side", &keep(&[("a.txt", Keep::Ours)]));
    let Merge::Conflict { files } = merge.unwrap() else {
        panic!("a conflict was expected");
    };
    assert_eq!(files, ["a.txt", "gone.txt"]);
    assert_eq!(repo.head().unwrap(), head);
    assert!(!repo.has_uncommitted_changes().unwrap());
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap(),
        "1\nmain\n3\n"
    );
}

#[test]
fn each_file_is_the_one_chosen() {
    let (_tmp, dir, repo) = lab();
    let chosen = keep(&[("a.txt", Keep::Theirs), ("gone.txt", Keep::Ours)]);
    let merge = repo.merge_keeping("side", &chosen).unwrap();
    assert!(matches!(merge, Merge::Merged { .. }));
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap(),
        "1\nside\n3\n"
    );
    assert_eq!(fs::read_to_string(dir.join("gone.txt")).unwrap(), "y\n");
    assert!(!repo.has_uncommitted_changes().unwrap());
    assert!(repo.is_ancestor("side", "HEAD").unwrap());
}

#[test]
fn a_file_the_kept_side_deleted_goes_away_and_a_united_one_is_written() {
    let (_tmp, dir, repo) = lab();
    let blob = repo.store_blob("a.txt", b"1\nboth\n3\n".to_vec()).unwrap();
    let chosen = keep(&[("a.txt", Keep::Blob(blob)), ("gone.txt", Keep::Theirs)]);
    repo.merge_keeping("side", &chosen).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap(),
        "1\nboth\n3\n"
    );
    assert!(!dir.join("gone.txt").exists());
    assert!(!repo.has_uncommitted_changes().unwrap());
}

#[test]
fn both_versions_stand_between_marks() {
    let (_tmp, _dir, repo) = lab();
    let work = tempfile::tempdir().unwrap();
    // What the human united of a file of that name.
    let saved = work.path().join("version-left.tmp");
    fs::write(&saved, "united").unwrap();
    let base = repo.common_commit("main", "side").unwrap().unwrap();
    let read = |rev: &str| repo.file_in(rev, "a.txt").unwrap().unwrap();
    let (left, right) = (read("main"), read("side"));
    let both = repo
        .both_versions(
            work.path(),
            &read(&base),
            (&left, &right),
            ("Screen", "Service"),
        )
        .unwrap();
    let both = String::from_utf8(both).unwrap();
    let expected = "1\n<<<<<<< Screen\nmain\n=======\nside\n>>>>>>> Service\n3\n";
    assert_eq!(both, expected);
    assert!(has_marks(&both));
    assert!(!has_marks("Title\n=======\n"));
    assert_eq!(fs::read_to_string(saved).unwrap(), "united");
    assert_eq!(fs::read_dir(work.path()).unwrap().count(), 1);
    assert_eq!(repo.file_in("side", "gone.txt").unwrap(), None);
}

#[test]
fn the_lines_a_version_adds_are_known() {
    let (_tmp, _dir, repo) = lab();
    let added =
        |base: &str, text: &str| repo.lines_added(base.as_bytes(), text.as_bytes()).unwrap();
    assert_eq!(added("1\n2\n3\n", "1\n2\n3\n"), []);
    // The ends of the lines are not a change, nor is a line that went away.
    assert_eq!(added("1\n2\n3\n", "1\r\n3\r\n"), []);
    assert_eq!(added("1\n2\n", "0\n1\nnew\nnew\n2\n"), [(1, 1), (3, 4)]);
    assert_eq!(added("", "a\nb\n"), [(1, 2)]);
}

#[test]
fn a_merge_left_open_is_dropped_and_the_rest_is_committed() {
    let (_tmp, dir, repo) = lab();
    assert!(!repo.abort_merge().unwrap());
    assert!(!repo.commit_everything("nothing").unwrap());
    let head = repo.head().unwrap();
    let merge = Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["merge", "side"])
        .output()
        .expect("git runs");
    assert!(!merge.status.success());
    assert!(repo.abort_merge().unwrap());
    assert_eq!(repo.head().unwrap(), head);
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap(),
        "1\nmain\n3\n"
    );

    fs::write(dir.join("new.txt"), "n").unwrap();
    assert!(repo.commit_everything("Work of the agent").unwrap());
    assert!(!repo.has_uncommitted_changes().unwrap());
    assert_eq!(
        git(&dir, &["log", "-1", "--format=%s"]),
        "Work of the agent"
    );
}
