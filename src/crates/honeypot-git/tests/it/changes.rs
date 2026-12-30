//! What changed between two moments of a working tree.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use honeypot_git::{Change, GitError, Repo};
use tempfile::TempDir;

use crate::common::copy_dir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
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

fn template_repo() -> &'static Path {
    static TEMPLATE: OnceLock<TempDir> = OnceLock::new();
    TEMPLATE
        .get_or_init(|| {
            let tmp = tempfile::tempdir().expect("tempdir");
            let dir = tmp.path().join("repo");
            fs::create_dir_all(&dir).expect("mkdir");
            git(&dir, &["init", "-q", "-b", "main"]);
            fs::write(dir.join("a.txt"), "1\n2\n3\n").expect("write");
            fs::write(dir.join("b.txt"), "alpha\nbeta\ngamma\n").expect("write");
            git(&dir, &["add", "-A"]);
            git(&dir, &["commit", "-q", "-m", "first"]);
            tmp
        })
        .path()
}

fn lab() -> (TempDir, PathBuf, Repo) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("repo");
    copy_dir(&template_repo().join("repo"), &dir);
    let repo = Repo::open(&dir).expect("open");
    (tmp, dir, repo)
}

#[test]
fn files_edited_added_deleted_and_renamed_are_told_apart() {
    let (_tmp, dir, repo) = lab();
    let before = repo.create_checkpoint("e", "one").expect("checkpoint");
    fs::write(dir.join("a.txt"), "1\ntwo\n3\n4\n").expect("write");
    fs::rename(dir.join("b.txt"), dir.join("caf\u{e9} \u{e9}t\u{e9}.txt")).expect("rename");
    fs::write(dir.join("z.txt"), "z\n").expect("write");
    let tree = repo.working_tree_id().expect("tree");
    let changes = repo
        .changes_between(&before.reference, &tree)
        .expect("changes");
    let seen: Vec<_> = changes
        .iter()
        .map(|c| {
            (
                c.path.as_str(),
                c.from.as_deref(),
                c.change,
                c.added,
                c.removed,
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("a.txt", None, Change::Modified, 2, 1),
            (
                "caf\u{e9} \u{e9}t\u{e9}.txt",
                Some("b.txt"),
                Change::Renamed,
                0,
                0
            ),
            ("z.txt", None, Change::Added, 1, 0),
        ]
    );
    // Looking changes nothing.
    assert!(git(&dir, &["diff", "--cached", "--name-only"]).is_empty());
}

#[test]
fn commits_are_counted_and_a_rewritten_branch_is_said() {
    let (_tmp, dir, repo) = lab();
    let base = repo.head().expect("head").expect("a commit");
    let none = repo.commits_since(Some(&base), 5).expect("commits");
    assert_eq!((none.total, none.rewritten), (0, false));
    for n in 0..3 {
        git(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", &format!("c{n}")],
        );
    }
    let since = repo.commits_since(Some(&base), 2).expect("commits");
    let titles: Vec<&str> = since.commits.iter().map(|c| c.title.as_str()).collect();
    assert_eq!((titles.as_slice(), since.total), (&["c2", "c1"][..], 3));

    let later = repo.head().expect("head").expect("a commit");
    git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
    assert!(
        repo.commits_since(Some(&later), 5)
            .expect("commits")
            .rewritten
    );
}

#[test]
fn a_checkpoint_kept_under_another_name_outlives_a_new_one() {
    let (_tmp, dir, repo) = lab();
    repo.create_checkpoint("e", "step").expect("checkpoint");
    let kept = repo.keep_checkpoint("e", "step", "start").expect("kept");
    fs::write(dir.join("a.txt"), "changed\n").expect("write");
    let again = repo.create_checkpoint("e", "step").expect("checkpoint");
    let show = |rev: &str| git(&dir, &["show", &format!("{rev}:a.txt")]);
    assert_eq!(show(&kept), "1\n2\n3");
    assert_eq!(show(&again.reference), "changed");
}

#[test]
fn a_content_that_was_written_is_held_and_another_is_not() {
    let (_tmp, dir, repo) = lab();
    fs::write(dir.join("a.txt"), "changed").expect("write");
    let tree = repo.working_tree_id().expect("tree");
    assert!(repo.holds_tree(&tree).expect("asked"));
    assert!(!repo.holds_tree(&"1".repeat(40)).expect("asked"));
}

#[test]
fn a_command_that_takes_too_long_is_given_up() {
    let (_tmp, _dir, repo) = lab();
    let repo = repo.within(Duration::ZERO);
    let given_up = repo.working_tree_id();
    assert!(
        matches!(given_up, Err(GitError::TimedOut(_))),
        "{given_up:?}"
    );
    let repo = repo.within(Duration::from_secs(120));
    repo.working_tree_id().expect("tree");
}

#[test]
fn snapshots_are_compared_renamed_and_forgotten_one_by_one() {
    let (_tmp, dir, repo) = lab();
    let one = repo.create_checkpoint("e", "one").expect("checkpoint");
    fs::write(dir.join("a.txt"), "1\ntwo\n3\n").expect("write");
    fs::write(dir.join("b[1].txt"), "new\n").expect("write");
    let two = repo.create_checkpoint("e", "two").expect("checkpoint");
    let (from, to) = (&one.reference, &two.reference);
    let all = repo.diff_between(from, to, &[]).expect("diff");
    assert!(all.contains("+two") && all.contains("b/b[1].txt"));
    // A path is a path, not a pattern.
    let only = ["b[1].txt".to_owned()];
    let part = repo.diff_between(from, to, &only).expect("diff");
    assert!(part.contains("+new") && !part.contains("+two"));
    assert!(repo.diff_between("--output=x", to, &[]).is_err());

    let kept = repo.keep_revision("e", from, "kept").expect("keep");
    let gone = repo.forget_checkpoints("e", |name| name == "one");
    assert_eq!(gone.expect("forget"), 1);
    assert!(repo.resolve(from).expect("resolve").is_none());
    let same = repo.diff_between(&kept, to, &[]).expect("diff");
    assert!(same.contains("+two"));
    assert!(repo.keep_revision("e", from, "again").is_err());
    // They go with the others.
    repo.delete_checkpoints("e").expect("delete");
    assert!(repo.resolve(&kept).expect("resolve").is_none());
}
