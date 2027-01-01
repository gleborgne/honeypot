use super::*;
use honeypot_client::ChangedFile;
use honeypot_core::AgentRef;

fn place(id: &str, branch: &str, change: impl FnOnce(&mut PlaceGit)) -> TaskPlace {
    let mut git = PlaceGit {
        branch: Some(branch.into()),
        main: Some("main".into()),
        has_remote: true,
        can_propose: true,
        revision: "r1".into(),
        ..PlaceGit::default()
    };
    change(&mut git);
    TaskPlace {
        id: id.into(),
        kind: match branch {
            "main" => PlaceKind::Project,
            _ => PlaceKind::Worktree,
        },
        name: id.into(),
        project: Some("demo".into()),
        path: "C:/p".into(),
        git: Some(git),
    }
}

fn file(change: PlaceFileChange) -> ChangedFile {
    ChangedFile {
        path: "a.rs".into(),
        change,
        added: 1,
        removed: 0,
    }
}

fn one(places: &[TaskPlace], merged_in: Option<&str>) -> WorkLine {
    let mut lines = work_lines(places, merged_in);
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines.remove(0)
}

fn settled(line: &WorkLine) -> Vec<bool> {
    line.facts.iter().map(|fact| fact.settled).collect()
}

#[test]
fn a_finished_branch_offers_both_ways() {
    let home = place("demo", "main", |git| {
        git.files = vec![file(PlaceFileChange::Modified)];
    });
    let work = place("run", "hp/a", |git| (git.to_merge, git.unpushed) = (2, 2));
    // The files of the human in their own folder are not the work of the task.
    let line = one(&[home, work], None);
    assert_eq!(
        (line.place.as_str(), line.merge, line.propose),
        ("run", true, true)
    );
    // Committed, not in main, not sent.
    assert_eq!(settled(&line), [true, false, false]);
    assert!(!line.question(Way::Merge).commits);
}

#[test]
fn files_not_committed_are_committed_on_the_way() {
    let work = place("run", "hp/a", |git| {
        git.files = vec![file(PlaceFileChange::Added)]
    });
    let line = one(&[work], None);
    assert!(line.merge && line.propose);
    assert!(line.question(Way::Merge).commits && line.question(Way::PullRequest).commits);
}

#[test]
fn nothing_leaves_while_an_agent_works_or_a_conflict_is_open() {
    let busy = place("run", "hp/a", |git| {
        git.to_merge = 1;
        git.agents = vec![AgentRef {
            execution: "e1".into(),
            agent: "dev".into(),
        }];
    });
    let conflict = place("run", "hp/a", |git| {
        git.files = vec![file(PlaceFileChange::Conflicted)];
    });
    for work in [busy, conflict] {
        let line = one(&[work], None);
        assert!(!line.merge && !line.propose);
    }
}

#[test]
fn a_site_that_takes_none_still_lets_merge() {
    let work = place("run", "hp/a", |git| {
        (git.to_merge, git.can_propose) = (1, false)
    });
    let line = one(&[work], None);
    assert!(line.merge && !line.propose);
}

#[test]
fn an_open_pull_request_is_opened_or_gets_what_is_new() {
    let open = |unpushed| {
        place("run", "hp/a", |git| {
            (git.to_merge, git.unpushed) = (2, unpushed);
            git.pull_request = Some("https://github.com/a/b/pull/1".into());
        })
    };
    let sent = one(&[open(0)], None);
    assert!(sent.pull_request.is_some() && !sent.propose && sent.merge);
    let more = one(&[open(1)], None);
    assert!(more.propose);
    assert_ne!(
        more.label(Way::PullRequest),
        one(&[place("r", "b", |g| g.to_merge = 1)], None).label(Way::PullRequest)
    );
}

#[test]
fn merged_work_says_whether_main_is_sent() {
    let home = |unpushed| place("demo", "main", |git| git.unpushed = unpushed);
    let work = place("run", "hp/a", |_| {});
    let line = one(&[home(3), work.clone()], Some("main"));
    assert_eq!(settled(&line), [true, true, false]);
    assert!(!line.merge && !line.propose);
    assert_eq!(
        settled(&one(&[home(0), work.clone()], Some("main"))),
        [true; 3]
    );
    // Nothing was seen to be merged: a branch just started says nothing.
    assert_eq!(work_lines(&[home(3), work], None), []);
}

#[test]
fn a_task_on_the_branch_of_the_human_has_nothing_to_merge() {
    let home = place("demo", "main", |git| {
        git.files = vec![file(PlaceFileChange::Modified)];
    });
    let line = one(&[home], None);
    assert!(!line.merge && !line.propose);
    assert_eq!(settled(&line), [false]);
    assert_eq!(work_lines(&[place("demo", "main", |_| {})], None), []);
}
