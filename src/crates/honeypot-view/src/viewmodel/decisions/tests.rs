use super::*;

fn stuck(id: &str, task: &str, rule: StallRule, details: StallDetails) -> Decision {
    Decision {
        body: DecisionBody::StuckAlert {
            rule,
            agent: Some("dev".into()),
            details,
        },
        id: id.into(),
        task: task.into(),
        ..question(task, 1)
    }
}

#[test]
fn each_stall_rule_reads_as_one_sentence_in_both_languages() {
    let say = |lang: &str, rule, details: &StallDetails| {
        stall_sentence_with(
            &|k, a| honeypot_i18n::translate_in(lang, k, a),
            rule,
            details,
        )
    };
    let minutes = StallDetails {
        minutes: Some(25),
        ..Default::default()
    };
    assert_eq!(
        say("fr", StallRule::NoProgress, &minutes),
        "Aucun progrès depuis 25 min"
    );
    assert_eq!(
        say("en", StallRule::NoProgress, &minutes),
        "No progress for 25 min"
    );
    let error = StallDetails {
        count: Some(4),
        error: Some("\n  test x failed\nsecond line".into()),
        ..Default::default()
    };
    assert_eq!(
        say("fr", StallRule::RepeatedError, &error),
        "Même erreur 4 fois : test x failed"
    );
    let long = StallDetails {
        count: Some(3),
        error: Some("e".repeat(300)),
        ..Default::default()
    };
    let sentence = say("en", StallRule::RepeatedError, &long);
    assert!(sentence.starts_with("Same error 3 times: eee"));
    assert!(sentence.ends_with('…') && sentence.chars().count() < 140);
    let turn = StallDetails {
        iteration: Some(3),
        max_iterations: Some(3),
        ..Default::default()
    };
    assert_eq!(
        say("fr", StallRule::LoopNearMax, &turn),
        "Dernier tour de boucle (3/3) sans approbation"
    );
    assert_eq!(
        say("en", StallRule::LoopNearMax, &turn),
        "Last loop turn (3/3) without approval"
    );
    // Details the service left out: a sentence without them, never a broken one.
    let none = StallDetails::default();
    assert_eq!(
        say("en", StallRule::NoProgress, &none),
        "No progress for a while"
    );
    assert_eq!(
        say("en", StallRule::LoopNearMax, &none),
        "Last loop turn without approval"
    );
}

#[test]
fn dismiss_is_the_only_choice_of_a_stuck_alert() {
    let alert = stuck("a", "t1", StallRule::NoProgress, StallDetails::default());
    assert_eq!(decision_kind(&alert), DecisionKind::Stuck);
    assert_eq!(decision_choices(&alert.body), vec![Choice::DismissAlert]);
}

/// An open question of `task`, asked `minutes_ago`.
fn question(task: &str, minutes_ago: u32) -> Decision {
    Decision {
        id: format!("r-{task}-{minutes_ago}").into(),
        execution: "e".into(),
        task: task.into(),
        task_title: "T".into(),
        project: "honeypot".into(),
        project_name: "HoneyPot".into(),
        step: "s".into(),
        minutes_ago,
        asked_at: None,
        body: DecisionBody::Question {
            text: String::new(),
            options: vec![],
        },
        overdue: false,
        concierge_until: None,
        agent_at_work: false,
    }
}

fn permission_body() -> DecisionBody {
    DecisionBody::Permission {
        agent: "dev".into(),
        command: "Bash: ls".into(),
        reason: String::new(),
        tool: "Bash".into(),
        input: serde_json::json!({ "command": "ls" }),
    }
}

#[test]
fn choices_follow_the_card_order_and_answers_are_primary() {
    use crate::style::BtnKind;
    assert_eq!(
        decision_choices(&permission_body()),
        [
            Choice::AllowOnce,
            Choice::AllowProject,
            Choice::AllowAgent,
            Choice::Deny
        ]
    );
    let failure = DecisionBody::StepFailure {
        agent: None,
        error: "boom".into(),
    };
    assert_eq!(decision_choices(&failure)[0], Choice::FixIt);
    let question = DecisionBody::Question {
        text: "?".into(),
        options: vec!["a".into(), "b".into()],
    };
    assert_eq!(
        decision_choices(&question),
        [Choice::Option(0), Choice::Option(1), Choice::PauseTask]
    );
    let review = |verdict: Option<VerdictKind>| DecisionBody::DiffReview {
        summary: String::new(),
        files: 0,
        last_step: true,
        unchanged: false,
        verdict: verdict.map(|kind| VerdictView {
            kind,
            agent: "rev".into(),
            points: vec!["No test.".into()],
            criteria: vec![],
        }),
    };
    for free in [None, Some(VerdictKind::Approved)] {
        assert_eq!(
            decision_choices(&review(free)),
            [Choice::OpenReview, Choice::ApproveReview]
        );
    }
    let blocked = review(Some(VerdictKind::ChangesRequested));
    assert_eq!(decision_choices(&blocked), [Choice::OpenReview]);
    assert_eq!(choice_style(Choice::ApproveReview), BtnKind::Secondary);
    // No answer is amber: the accent only marks "your turn".
    for choice in [
        Choice::AllowOnce,
        Choice::ApprovePlan,
        Choice::FixIt,
        Choice::OpenReview,
    ] {
        assert_eq!(choice_style(choice), BtnKind::Primary);
    }
    assert_eq!(choice_style(Choice::Retry), BtnKind::Secondary);
    assert_eq!(choice_style(Choice::Deny), BtnKind::Danger);
}

#[test]
fn the_alerts_of_one_task_share_a_card_and_nothing_else_does() {
    let alert =
        |id: &str, task: &str| stuck(id, task, StallRule::NoProgress, StallDetails::default());
    let mut asked = question("t1", 1);
    asked.id = "q".into();
    let inbox = [
        alert("a", "t1"),
        asked,
        alert("b", "t2"),
        alert("c", "t1"),
        question("t2", 1),
    ];
    let cards: Vec<Vec<String>> = decisions_by_card(&inbox)
        .iter()
        .map(|card| card.iter().map(|d| d.id.to_string()).collect())
        .collect();
    let last = inbox[4].id.to_string();
    assert_eq!(
        cards,
        [
            vec!["a".to_owned(), "c".to_owned()],
            vec!["q".to_owned()],
            vec!["b".to_owned()],
            vec![last],
        ]
    );

    let of = |ids: &[usize]| ids.iter().map(|n| &inbox[*n]).collect::<Vec<_>>();
    let one = stalls_sentence(&of(&[0, 1])).unwrap();
    assert_eq!(
        one,
        stall_sentence(StallRule::NoProgress, &StallDetails::default())
    );
    let two = stalls_sentence(&of(&[0, 1, 3])).unwrap();
    assert!(two.starts_with('2') && two.ends_with(&one), "{two}");
    assert_eq!(stalls_sentence(&of(&[1])), None);
}
