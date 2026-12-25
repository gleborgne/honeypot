use honeypot_client::mock::MockClient;

use super::*;

fn t(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn commit(id: &str) -> CodeCommit {
    CodeCommit {
        id: format!("{id:0<40}"),
        title: format!("title of {id}"),
        at: Some(t("2026-12-20T10:00:00Z")),
    }
}

fn branch(name: &str, online: Option<&str>) -> CodeBranch {
    CodeBranch {
        name: name.into(),
        online: online.map(commit),
        here: true,
        local: None,
        commits: vec![],
        ahead: 0,
        behind: 0,
    }
}

/// The branch with these commits of its own, newest first.
fn with(branch: CodeBranch, own: &[&str], behind: u32) -> CodeBranch {
    CodeBranch {
        local: own.first().map(|id| commit(id)),
        commits: own.iter().map(|id| commit(id)).collect(),
        ahead: own.len() as u32,
        behind,
        ..branch
    }
}

fn repo(project: &str, name: &str, branches: Vec<CodeBranch>) -> CodeRepo {
    CodeRepo {
        project: project.into(),
        name: name.into(),
        origin: Some("github.com/acme/site".into()),
        online: CodeOnline::Reached,
        main: Some("main".into()),
        branch: Some("main".into()),
        head: Some(commit("0ld")),
        branches,
        changed_files: 0,
        missing: None,
    }
}

fn answer(repos: Vec<CodeRepo>) -> CodeAnswer {
    CodeAnswer { repos }
}

fn send() -> Choices {
    Choices {
        send: true,
        ..Choices::default()
    }
}

fn on(name: &str) -> Choices {
    Choices {
        branches: [("web".to_owned(), name.to_owned())].into(),
        ..Choices::default()
    }
}

/// `(branch, first letters of the commit)` of the only repository.
fn start(plan: &Plan) -> (String, String) {
    let departure = plan.departure().unwrap();
    let [only] = &departure.code[..] else {
        panic!("{departure:?}")
    };
    (only.branch.clone(), only.commit[..2].to_owned())
}

#[test]
fn commits_leave_this_computer_only_when_asked() {
    let there = answer(vec![repo("w", "web", vec![branch("main", Some("a1"))])]);
    let mine = with(branch("main", Some("a1")), &["c3", "b2"], 0);
    let here = answer(vec![repo("site", "code", vec![mine])]);

    let plan = Plan::new(&there, &here, &Choices::default());
    assert_eq!(plan.repos[0].own.as_ref().unwrap().count, 2);
    assert_eq!(start(&plan), ("main".into(), "a1".into()));
    assert_eq!(plan.departure().unwrap().push, []);

    let plan = Plan::new(&there, &here, &send());
    assert_eq!(start(&plan), ("main".into(), "c3".into()));
    let departure = plan.departure().unwrap();
    // The names this computer knows for the push, those of the run for the start.
    let push = &departure.push[0];
    assert_eq!(
        (push.project.as_str(), push.repo.as_str()),
        ("site", "code")
    );
    assert_eq!(push.commit, commit("c3").id);
    assert_eq!(departure.code[0].repo, "web");
}

#[test]
fn a_branch_that_went_on_online_is_not_pushed_over() {
    let there = answer(vec![repo("w", "web", vec![branch("main", Some("d4"))])]);
    let mine = with(branch("main", Some("d4")), &["b2"], 1);
    let here = answer(vec![repo("w", "web", vec![mine])]);
    let plan = Plan::new(&there, &here, &send());
    assert!(plan.repos[0].own.as_ref().unwrap().push.is_none());
    assert_eq!(plan.sendable().count(), 0);
    assert_eq!(start(&plan), ("main".into(), "d4".into()));
    assert!(own_line(&plan.repos[0], "tower").is_some());
}

#[test]
fn commits_already_online_there_are_not_only_here() {
    // The other machine looked after the push, this one before.
    let there = answer(vec![repo("w", "web", vec![branch("main", Some("b2"))])]);
    let mine = with(branch("main", Some("a1")), &["b2"], 0);
    let here = answer(vec![repo("w", "web", vec![mine])]);
    let plan = Plan::new(&there, &here, &Choices::default());
    assert_eq!(plan.repos[0].own, None);
}

#[test]
fn every_branch_of_both_can_be_chosen() {
    let there = answer(vec![repo(
        "w",
        "web",
        vec![branch("main", Some("a1")), branch("fix", Some("f6"))],
    )]);
    let mut ours = repo(
        "w",
        "web",
        vec![
            branch("main", Some("a1")),
            branch("mine", Some("e5")),
            with(branch("export", None), &["c3", "b2"], 0),
        ],
    );
    ours.branch = Some("mine".into());
    let mut there = there;
    there.repos[0].branches.push(branch("mine", Some("e5")));
    let here = answer(vec![ours]);

    let plan = Plan::new(&there, &here, &Choices::default());
    let rows: Vec<_> = (plan.repos[0].branches.iter())
        .map(|b| (b.name.as_str(), b.kind, b.chosen))
        .collect();
    assert_eq!(
        rows,
        [
            ("main", BranchKind::Usual, true),
            ("mine", BranchKind::Mine, false),
            ("export", BranchKind::OnlyHere(2), false),
            ("fix", BranchKind::OnlineOnly, false),
        ]
    );
    // Choosing a branch of this computer only is asking to put it online.
    let plan = Plan::new(&there, &here, &on("export"));
    assert_eq!(start(&plan), ("export".into(), "c3".into()));
    assert_eq!(plan.departure().unwrap().push.len(), 1);
    // A branch deleted since goes back to the usual one.
    let plan = Plan::new(&there, &here, &on("gone"));
    assert_eq!(start(&plan), ("main".into(), "a1".into()));
}

#[test]
fn an_old_copy_must_be_accepted() {
    let mut refused = repo("w", "web", vec![]);
    refused.online = CodeOnline::Refused {
        why: "Permission denied (publickey)".into(),
    };
    let there = answer(vec![refused]);
    let mut ours = repo("w", "web", vec![branch("main", Some("a1"))]);
    ours.missing = Some(14);
    let here = answer(vec![ours]);
    let plan = Plan::new(&there, &here, &Choices::default());
    assert_eq!(plan.departure(), None);

    honeypot_i18n::set_locale("en");
    let said = refusal(&plan, "tower").unwrap();
    assert!(said.text.contains("tower") && said.detail.contains("publickey"));
    let line = as_is_lines(&plan, t("2026-12-25T10:00:00Z")).remove(0);
    assert!(line.contains("0ld0000") && line.contains("14"), "{line}");

    let as_is = Choices {
        as_is: true,
        ..Choices::default()
    };
    // Nothing is said of the start: the run takes the copy as it is.
    let plan = Plan::new(&there, &here, &as_is);
    assert_eq!(plan.departure(), Some(Departure::default()));
}

#[test]
fn a_repository_without_an_online_one_does_not_block() {
    honeypot_i18n::set_locale("en");
    let mut alone = repo("w", "notes", vec![]);
    (alone.origin, alone.online) = (None, CodeOnline::None);
    let there = answer(vec![
        repo("w", "web", vec![branch("main", Some("a1"))]),
        alone,
    ]);
    let plan = Plan::new(&there, &CodeAnswer::default(), &Choices::default());
    let departure = plan.departure().unwrap();
    assert_eq!(departure.code.len(), 1);
    let now = t("2026-12-25T10:00:00Z");
    let (tone, text) = repo_state(&plan.repos[1], false, now);
    assert!(tone == Tone::Warning && text.contains("5 d ago"), "{text}");
}

#[test]
fn a_commit_it_does_not_have_takes_its_date_from_this_computer() {
    let mut there = repo("w", "web", vec![branch("main", Some("a1"))]);
    let online = there.branches[0].online.as_mut().unwrap();
    (online.title, online.at) = (String::new(), None);
    let here = answer(vec![repo("w", "web", vec![branch("main", Some("a1"))])]);
    let plan = Plan::new(&answer(vec![there]), &here, &Choices::default());
    let From::Online { commit, .. } = &plan.repos[0].from else {
        panic!()
    };
    assert!(commit.at.is_some());
}

#[test]
fn the_menu_finds_a_branch_by_its_words() {
    honeypot_i18n::set_locale("en");
    let row = |name: &str, kind| BranchRow {
        name: name.into(),
        kind,
        at: Some(t("2026-12-24T10:00:00Z")),
        chosen: false,
    };
    let mut all = vec![
        row("main", BranchKind::Usual),
        row("feature/Export-csv", BranchKind::OnlyHere(4)),
    ];
    let now = t("2026-12-25T10:00:00Z");
    let (rows, left) = menu_rows(&all, "csv feat", now);
    assert_eq!((rows.len(), left), (1, 0));
    assert_eq!(rows[0].right, "4 commits");
    let many = (0..60).map(|n| row(&format!("b{n}"), BranchKind::OnlineOnly));
    all.extend(many);
    let (rows, left) = menu_rows(&all, "", now);
    assert_eq!((rows.len(), left), (50, 12));
}

#[test]
fn the_choices_are_those_of_one_machine_and_its_projects() {
    let mut kept = Kept::default();
    kept.change(("tower", "web"), |c| c.send = true);
    assert!(kept.of(&("tower", "web")).send);
    // Never pushed because of a yes said about something else.
    assert!(!kept.of(&("laptop", "web")).send);
    assert!(!kept.of(&("tower", "api")).send);
    kept.change(("laptop", "web"), |c| c.as_is = true);
    let now = kept.of(&("laptop", "web"));
    assert!(now.as_is && !now.send);
    kept.move_to(|(machine, _)| (machine, "task"));
    assert!(kept.of(&("laptop", "task")).as_is);
    assert!(!kept.of(&("laptop", "web")).as_is);
}

#[test]
fn the_commits_go_first_or_nothing_starts() {
    let question = CodeQuestion {
        projects: vec!["site-web".into()],
        orchestration: "agent:dev".into(),
        repos: None,
        again: false,
    };
    let (pc, there) = (MockClient::new(), MockClient::new());
    let send = Choices {
        send: true,
        ..Default::default()
    };
    let twins = || question.projects.clone();
    let Seen::Known(plan) = see(&there, &pc, &question, twins(), &send) else {
        panic!("the demo answers at once");
    };
    let leaving = plan.departure().unwrap();
    assert_eq!(leaving.push.len(), 1);
    let sent = leaving.leave(&pc, &there, &question, || {
        let Seen::Known(plan) = see(&there, &pc, &question, twins(), &send) else {
            panic!("the demo answers at once");
        };
        Ok(plan.departure().unwrap().push.is_empty())
    });
    assert_eq!(sent, Ok(true));

    let shut_out = MockClient::new().without_access();
    let refused = leaving.leave(&shut_out, &there, &question, || -> ClientResult<()> {
        panic!("nothing starts")
    });
    assert!(matches!(refused, Err(ClientError::NotSent(_))));
}

#[test]
fn the_two_machines_of_the_demo_are_read() {
    let question = CodeQuestion {
        projects: vec!["site-web".into()],
        orchestration: "agent:dev".into(),
        repos: None,
        again: false,
    };
    let pc = MockClient::new();
    let ask = |there: &MockClient, choices: &Choices| {
        let twins = vec!["site-web".into()];
        match see(there, &pc, &question, twins, choices) {
            Seen::Known(plan) => plan,
            other => panic!("{other:?}"),
        }
    };
    let plan = ask(&MockClient::new(), &Choices::default());
    assert_eq!((plan.repos.len(), plan.changed_files()), (1, 3));
    assert!(ways(&plan, "tower").is_some() && changed_line(&plan).is_some());
    assert_eq!(own_commits(&plan.repos[0]).0.len(), 2);
    let refused = ask(&MockClient::new().without_access(), &Choices::default());
    assert_eq!(refused.departure(), None);
}
