//! The reduced reading of a place says what the commands it replaces said, whatever the graph.

use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

use honeypot_git::{OwnCommit, PlaceState, Repo, WorkState, place_state};

use crate::places::{Lab, commit, git};

fn commit_one(dir: &Path, name: &str) {
    commit(dir, &format!("{name}.txt"), name, name);
}

fn add_remote(lab: &Lab, name: &str) {
    let dir = lab.dir.path();
    git(dir, &["init", "-q", "--bare", "-b", "main", name]);
    let url = dir.join(name).to_string_lossy().into_owned();
    git(&lab.main, &["remote", "add", name, &url]);
}

/// Somebody else gives `main` of the remote a commit.
fn others_push(lab: &Lab, name: &str) {
    let parent = git(&lab.main, &["rev-parse", "origin/main"]);
    let tree = git(&lab.main, &["rev-parse", "origin/main^{tree}"]);
    let made = ["commit-tree", &tree, "-p", &parent, "-m", name];
    let made = git(&lab.main, &made);
    let to = format!("{made}:refs/heads/main");
    git(&lab.main, &["push", "-q", "origin", &to]);
    git(&lab.main, &["fetch", "-q", "origin"]);
}

fn described(line: &str) -> OwnCommit {
    let parts: Vec<&str> = line.split('\u{1f}').collect();
    OwnCommit {
        id: parts[0].to_owned(),
        short: parts[1].to_owned(),
        title: parts[2].to_owned(),
        author: parts[3].to_owned(),
        at: parts[4].parse().unwrap(),
        pushed: false,
    }
}

/// The address and the state as they were read before, one command for each thing.
fn one_by_one(dir: &Path) -> PlaceState {
    let ok = |args: &[&str]| {
        let out = Command::new("git").arg("-C").arg(dir).args(args).output();
        let out = out.unwrap();
        let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        out.status.success().then_some(text)
    };
    let names = git(dir, &["remote"]);
    let names: Vec<&str> = names.lines().collect();
    let first = (names.iter().find(|n| **n == "origin")).or(names.first());
    let branch = ok(&["symbolic-ref", "--short", "-q", "HEAD"]);
    let online = |name: &str| first.map(|remote| format!("refs/remotes/{remote}/{name}"));
    let is_there = |name: &String| ok(&["rev-parse", "--verify", "--quiet", name]).is_some();
    let default = online("HEAD").and_then(|head| {
        let target = ok(&["symbolic-ref", "-q", &head])?;
        let name = target.strip_prefix(&online("")?)?;
        is_there(&target).then(|| name.to_owned())
    });
    let main = default.or_else(|| {
        let usual = ["main", "master"].map(str::to_owned);
        usual.into_iter().find(|name| {
            is_there(&format!("refs/heads/{name}")) || online(name).is_some_and(|n| is_there(&n))
        })
    });
    let main_refs: Vec<String> = (main.iter())
        .flat_map(|main| [Some(format!("refs/heads/{main}")), online(main)])
        .flatten()
        .filter(is_there)
        .collect();
    let main_refs: Vec<&str> = main_refs.iter().map(String::as_str).collect();
    let on_main = branch.is_some() && branch == main;
    let ids = |args: &[&[&str]]| -> Vec<String> {
        let all = args.concat();
        git(dir, &all).lines().map(str::to_owned).collect()
    };
    let (own, here) = if on_main && first.is_none() {
        (Vec::new(), HashSet::new())
    } else if on_main {
        let own = ids(&[&["rev-list", "HEAD", "--not", "--remotes", "--"]]);
        (own.clone(), own.into_iter().collect())
    } else {
        let own = ids(&[&["rev-list", "HEAD", "--not"], &main_refs, &["--"]]);
        let here = ids(&[
            &["rev-list", "HEAD", "--not", "--remotes"],
            &main_refs,
            &["--"],
        ]);
        (own, here.into_iter().collect())
    };
    let behind = if on_main || main_refs.is_empty() {
        0
    } else {
        ids(&[&["rev-list"], &main_refs, &["--not", "HEAD", "--"]]).len()
    };
    let mut commits = Vec::new();
    if !own.is_empty() {
        let format = "--format=%H%x1f%h%x1f%s%x1f%an%x1f%ct";
        let own: Vec<&str> = own.iter().map(String::as_str).collect();
        let text = ids(&[&["log", "--no-walk=unsorted", format], &own]);
        for line in text {
            let mut commit = described(&line);
            commit.pushed = !on_main && !here.contains(&commit.id);
            commits.push(commit);
        }
    }
    let own_remote = branch.as_ref().and_then(|branch| {
        let name = ok(&["config", "--get", &format!("branch.{branch}.remote")])?;
        names.contains(&name.as_str()).then_some(name)
    });
    let to = own_remote.or(first.map(|name| (*name).to_owned()));
    PlaceState {
        remote_url: to.and_then(|name| ok(&["remote", "get-url", &name])),
        work: WorkState {
            head: ok(&["rev-parse", "HEAD"]),
            branch,
            main,
            commits,
            unpushed: here.len() as u32,
            pushed: (own.len() - here.len()) as u32,
            to_merge: if on_main { 0 } else { own.len() as u32 },
            behind_main: behind as u32,
            has_remote: first.is_some(),
            files: Vec::new(),
        },
    }
}

/// Every way to look says the same as the old one: live, for the first time, and again.
#[track_caller]
fn same(dir: &Path, what: &str) -> PlaceState {
    let old = one_by_one(dir);
    let again = place_state(dir).unwrap();
    // Any change of ours: nothing is kept after it.
    Repo::open(dir).unwrap().prune_worktrees().unwrap();
    assert_eq!(place_state(dir).unwrap(), old, "{what}, first");
    assert_eq!(place_state(dir).unwrap(), old, "{what}, again");
    assert_eq!(again, old, "{what}, with what was known before");
    assert_eq!(
        Repo::open(dir).unwrap().work_state().unwrap(),
        old.work,
        "{what}, live"
    );
    old
}

#[test]
fn the_same_answers_without_a_remote() {
    let lab = Lab::without_remote();
    same(&lab.topic, "nothing done");
    same(&lab.main, "on main");
    commit_one(&lab.topic, "a");
    commit_one(&lab.main, "m");
    let state = same(&lab.topic, "diverged").work;
    assert_eq!((state.to_merge, state.behind_main), (1, 1));
    git(&lab.topic, &["merge", "-q", "main", "-m", "main merged"]);
    commit_one(&lab.topic, "b");
    assert_eq!(same(&lab.topic, "main merged").work.to_merge, 3);
    git(&lab.topic, &["checkout", "-q", "--detach"]);
    commit_one(&lab.topic, "c");
    assert_eq!(same(&lab.topic, "detached").work.branch, None);
    git(&lab.main, &["merge", "-q", "hp/topic"]);
    same(&lab.topic, "detached, its branch merged");
    git(&lab.topic, &["checkout", "-q", "hp/topic"]);
    assert_eq!(same(&lab.topic, "merged").work.to_merge, 0);
    git(&lab.main, &["branch", "-q", "-m", "main", "trunk"]);
    let state = same(&lab.topic, "no main branch").work;
    assert_eq!((state.main, state.to_merge), (None, 5));
}

#[test]
fn the_same_answers_with_remotes() {
    let lab = Lab::new();
    same(&lab.topic, "nothing done");
    same(&lab.main, "main, pushed");
    for name in ["a", "b"] {
        commit_one(&lab.topic, name);
    }
    git(&lab.topic, &["push", "-q", "-u", "origin", "hp/topic"]);
    commit_one(&lab.topic, "c");
    commit_one(&lab.main, "here only");
    others_push(&lab, "online only");
    let state = same(&lab.topic, "both main branches moved").work;
    assert_eq!((state.unpushed, state.pushed), (1, 2));
    assert_eq!(state.behind_main, 2);
    assert_eq!(same(&lab.main, "main, not pushed").work.unpushed, 1);
    git(&lab.topic, &["merge", "-q", "origin/main", "-m", "online"]);
    assert_eq!(same(&lab.topic, "online main merged").work.behind_main, 1);
    git(
        &lab.main,
        &["merge", "-q", "hp/topic", "-m", "topic merged"],
    );
    same(&lab.topic, "merged here, not online");
    git(&lab.topic, &["checkout", "-q", "--detach", "hp/topic~1"]);
    same(&lab.topic, "detached");

    // Another default branch, then a second remote the branch goes to.
    git(&lab.topic, &["checkout", "-q", "hp/topic"]);
    git(
        &lab.main,
        &["push", "-q", "origin", "main~1:refs/heads/develop"],
    );
    git(&lab.main, &["remote", "set-head", "origin", "develop"]);
    assert_eq!(
        same(&lab.topic, "develop").work.main.as_deref(),
        Some("develop")
    );
    add_remote(&lab, "another");
    git(&lab.topic, &["push", "-q", "-u", "another", "hp/topic"]);
    let url = same(&lab.topic, "two remotes").remote_url.unwrap();
    assert!(url.ends_with("another"), "{url}");
    git(&lab.main, &["config", "branch.hp/topic.remote", "ghost"]);
    let url = same(&lab.topic, "an unknown remote").remote_url.unwrap();
    assert!(url.ends_with("remote"), "{url}");
    // The default branch is no longer there.
    git(
        &lab.main,
        &["update-ref", "-d", "refs/remotes/origin/develop"],
    );
    same(&lab.topic, "a default branch that is gone");
}
