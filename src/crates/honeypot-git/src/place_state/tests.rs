//! How many programs a look starts, and when what is kept is forgotten. That the answers are the
//! same as before is in `tests/it/place_state.rs`.

use std::process::Command;

use tempfile::TempDir;

use super::*;
use crate::cmd::started;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output();
    let out = out.expect("git runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {said}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit(dir: &Path, name: &str) {
    fs::write(dir.join(name), format!("{name}\n")).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", name]);
}

/// A file written long enough ago to be trusted.
fn write_earlier(dir: &Path, name: &str, text: &str, minutes: u64) {
    fs::write(dir.join(name), text).unwrap();
    let file = fs::File::options().write(true).open(dir.join(name));
    let at = SystemTime::now() - Duration::from_secs(60 * minutes);
    file.unwrap().set_modified(at).unwrap();
}

/// A repository on `main`, and a working tree on `topic`.
struct Lab {
    tmp: TempDir,
    main: PathBuf,
    topic: PathBuf,
}

impl Lab {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let (main, topic) = (tmp.path().join("main"), tmp.path().join("topic"));
        git(tmp.path(), &["init", "-q", "-b", "main", "main"]);
        let settings = [
            ("user.name", "Test"),
            ("user.email", "test@example.com"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
            ("maintenance.auto", "false"),
        ];
        for (key, value) in settings {
            git(&main, &["config", key, value]);
        }
        commit(&main, "start");
        let path = topic.to_string_lossy().into_owned();
        git(&main, &["worktree", "add", "-q", "-b", "topic", &path]);
        Self { tmp, main, topic }
    }

    fn with_remote() -> Self {
        let lab = Self::new();
        git(lab.tmp.path(), &["init", "-q", "--bare", "remote"]);
        let url = lab.tmp.path().join("remote");
        let url = url.to_string_lossy();
        git(&lab.main, &["remote", "add", "origin", &url]);
        git(&lab.main, &["push", "-q", "origin", "main"]);
        lab
    }
}

#[test]
fn an_address_is_rewritten_as_git_does() {
    let lab = Lab::new();
    git(&lab.main, &["remote", "add", "origin", "gh:acme/shop"]);
    let url = || place_state(&lab.topic).unwrap().remote_url;
    assert_eq!(url().as_deref(), Some("gh:acme/shop"));
    let key = "url.https://github.com/.insteadOf";
    git(&lab.main, &["config", key, "gh:"]);
    assert_eq!(url().as_deref(), Some("https://github.com/acme/shop"));
    let (_, programs) = started::during(&lab.topic, || place_state(&lab.topic).unwrap());
    assert_eq!(programs, ["for-each-ref", "status"]);
}

#[test]
fn a_second_look_starts_two_programs() {
    let lab = Lab::with_remote();
    let look = |dir: &Path| started::during(dir, || place_state(dir).unwrap()).1;
    let first = ["config", "for-each-ref", "log", "status"];
    let again = ["for-each-ref", "status"];
    assert_eq!(look(&lab.topic), first);
    assert_eq!(look(&lab.topic), again);
    // The settings are those of the repository, whatever the working tree.
    assert_eq!(look(&lab.main), ["for-each-ref", "log", "status"]);
    assert_eq!(look(&lab.main), again);

    // Without HoneyPot: seen, and only what it changes is read.
    commit(&lab.topic, "a");
    let moved = ["for-each-ref", "log", "rev-list", "status"];
    assert_eq!(look(&lab.topic), moved);
    assert_eq!(look(&lab.topic), again);
    write_earlier(&lab.topic, "a", "other\n", 9);
    write_earlier(&lab.topic, "new", "1\n2\n", 9);
    let dirty = ["diff", "for-each-ref", "status"];
    assert_eq!(look(&lab.topic), dirty);
    assert_eq!(look(&lab.topic), again);
    // As long as before: its date says it.
    write_earlier(&lab.topic, "new", "1 2\n", 8);
    assert_eq!(look(&lab.topic), dirty);
    let files = place_state(&lab.topic).unwrap().work.files;
    let lines: Vec<_> = files.iter().map(|f| (f.added, f.removed)).collect();
    assert_eq!(lines, [(1, 1), (1, 0)]);
    // Written just now: it may be again, with the same date.
    fs::write(lab.topic.join("new"), "1\n").unwrap();
    assert_eq!(look(&lab.topic), dirty);
    assert_eq!(look(&lab.topic), dirty);

    // At most, for everything at once.
    forget(&lab.main);
    let all = [
        "config",
        "diff",
        "for-each-ref",
        "log",
        "rev-list",
        "status",
    ];
    assert_eq!(look(&lab.topic), all);
}

#[test]
fn our_actions_and_new_settings_are_forgotten() {
    let lab = Lab::with_remote();
    let config = |dir: &Path| {
        let (_, all) = started::during(dir, || place_state(dir).unwrap());
        all.contains(&"config".to_owned())
    };
    let repo = Repo::open(&lab.topic).unwrap();
    assert!(config(&lab.topic) && !config(&lab.topic));
    fs::write(lab.topic.join("a"), "a").unwrap();
    repo.commit_all("a").unwrap();
    assert!(config(&lab.main), "the other working tree too");
    repo.push_branch().unwrap();
    assert!(config(&lab.topic) && !config(&lab.topic));
    assert_eq!(place_state(&lab.topic).unwrap().work.pushed, 1);
    repo.merge_into_main().unwrap();
    assert!(config(&lab.topic) && !config(&lab.topic));
    assert_eq!(place_state(&lab.topic).unwrap().work.to_merge, 0);
    let dir = lab.tmp.path().join("other");
    repo.create_worktree(&dir, "other", "main").unwrap();
    assert!(config(&lab.topic));
    // In a terminal: the file of the settings changed.
    git(&lab.main, &["config", "branch.topic.remote", "nowhere"]);
    assert!(config(&lab.topic) && !config(&lab.topic));

    // What is read live keeps nothing and takes nothing.
    let (_, live) = started::during(&repo.root, || repo.work_state().unwrap());
    assert_eq!(live, ["config", "for-each-ref", "log", "status"]);
}

#[test]
fn a_look_that_began_before_an_action_keeps_nothing() {
    let lab = Lab::new();
    let kept = Kept::of(&lab.topic);
    forget(&lab.main);
    kept.keep_remotes(&Remotes::default());
    assert!(Kept::of(&lab.topic).remotes().is_none());
}

#[test]
fn no_repository_and_a_broken_one() {
    let tmp = tempfile::tempdir().unwrap();
    git(tmp.path(), &["init", "-q", "-b", "trunk", "new"]);
    let new = tmp.path().join("new");
    write_earlier(&new, "a", "1\n2\n", 9);
    for _ in 0..2 {
        let state = place_state(&new).unwrap();
        assert_eq!((state.work.head, state.remote_url), (None, None));
        assert_eq!(state.work.branch.as_deref(), Some("trunk"));
        assert_eq!(state.work.files[0].added, 2);
    }
    fs::write(new.join(".git/HEAD"), "nonsense").unwrap();
    let error = place_state(&new).unwrap_err();
    assert!(
        matches!(error, crate::GitError::NotARepository(_)),
        "{error}"
    );
}
