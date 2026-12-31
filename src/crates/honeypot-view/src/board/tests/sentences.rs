//! Each case of the one sentence of a task, in French and in English.

use honeypot_client::board::{DocumentName, ReportBrief};
use honeypot_client::{CirclesCause, DecisionBody, StallDetails, StallRule, VerdictKind};
use honeypot_core::projection::{Activity, FactKind, FileCount, PlanKind, WaitReason};
use honeypot_core::{AgentRunStatus, ExecutionStatus, KanbanColumn};

use super::sample::*;
use super::*;

const LEFT: &str = "Il me reste le pied de page.";

/// A task with everything: only what comes first may be told.
fn full() -> One {
    let mut one = One::running();
    let glance = one.glance();
    glance.said = Some(said(LEFT, 1));
    glance.tests = Some(passed(212, 2));
    glance.action = Some(action("Edit", Activity::Editing, "src/board.rs", 3));
    one
}

#[test]
fn first_what_the_human_decides_when_nobody_works() {
    let text = "Garder l'ancien raccourci ?";
    let one = full().idle(ExecutionStatus::Running).asks(question(text));
    let say = one.say();
    assert_eq!((say.kind, say.mood), (SayKind::Decision, Mood::Yours));
    assert_eq!(say.whole(), text);
    one.on(|row, _| assert_eq!(row.group, Group::YourTurn));
}

#[test]
fn a_question_comes_first_even_while_work_continues() {
    let one = full().asks(question("Garder l'ancien raccourci ?"));
    assert_eq!(one.say().kind, SayKind::Decision);
    one.on(|row, _| {
        assert_eq!(row.group, Group::Moving);
        assert!(row.decision.is_some() && !is_held_by_you(row));
    });
}

#[test]
fn a_failed_step_needs_the_human_even_when_others_work() {
    let one = full().asks(DecisionBody::StepFailure {
        agent: None,
        error: "cargo test: exit 101".into(),
    });
    let say = one.say();
    assert_eq!((say.kind, say.mood), (SayKind::Decision, Mood::Alert));
    one.on(|row, _| assert_eq!(row.group, Group::YourTurn));
}

#[test]
fn a_permission_says_what_it_does_then_why() {
    let body = permission("npm install", "Il me manque une dépendance");
    let one = One::running().idle(ExecutionStatus::Running).asks(body);
    let [fr, en] = one.says();
    assert!(fr.starts_with("Autoriser "), "{fr}");
    assert!(en.starts_with("Allow "), "{en}");
    for text in [&fr, &en] {
        assert!(text.contains("npm install"), "{text}");
        assert!(text.ends_with("? Il me manque une dépendance."), "{text}");
    }
    let short = one.say().short;
    assert!(short.ends_with('?') && !short.contains("manque"), "{short}");
}

#[test]
fn what_cannot_be_undone_is_said_before_the_reason_of_the_agent() {
    let body = permission("rm -rf build", "Je repars de zéro");
    let one = One::running().idle(ExecutionStatus::Running).asks(body);
    let warnings = both(|| tr("ui.permission.irreversible"));
    for (text, warning) in one.says().iter().zip(warnings) {
        let (warning, reason) = (text.find(&warning), text.find("Je repars"));
        assert!(warning.is_some() && warning < reason, "{text}");
    }
}

fn review(kind: VerdictKind, points: &[&str]) -> One {
    let verdict = honeypot_client::VerdictView {
        kind,
        points: points.iter().map(|p| p.to_string()).collect(),
        ..verdict_of_the_demo()
    };
    let body = DecisionBody::DiffReview {
        summary: "Le menu marche au clavier".into(),
        files: 3,
        last_step: true,
        unchanged: false,
        verdict: Some(verdict),
    };
    One::running()
        .idle(ExecutionStatus::WaitingReview)
        .asks(body)
}

#[test]
fn a_review_says_the_work_is_finished_and_what_is_expected() {
    let body = DecisionBody::DiffReview {
        summary: "Le menu marche au clavier".into(),
        files: 3,
        last_step: true,
        unchanged: false,
        verdict: None,
    };
    let one = One::running().idle(ExecutionStatus::WaitingReview);
    assert_eq!(
        one.asks(body).says(),
        [
            "Le travail est fini. Le menu marche au clavier. Relis-le, puis valide ou demande des corrections.",
            "The work is finished. Le menu marche au clavier. Review it, then approve it or ask for fixes.",
        ]
    );
}

pub(super) fn verdict_of_the_demo() -> honeypot_client::VerdictView {
    let verdict = data().inbox.into_iter().find_map(|d| match d.body {
        DecisionBody::DiffReview { verdict, .. } => verdict,
        _ => None,
    });
    verdict.expect("a verdict in the demo")
}

#[test]
fn a_review_says_what_the_reviewer_found_first() {
    let fix = VerdictKind::ChangesRequested;
    assert_eq!(
        review(fix, &["Le thème se perd"]).says(),
        [
            "À relire. Le relecteur demande une correction : Le thème se perd.",
            "To review. The reviewer asks for a fix: Le thème se perd.",
        ]
    );
    assert_eq!(
        review(fix, &["Le thème se perd.", "Un test manque"]).says(),
        [
            "À relire. Le relecteur demande 2 corrections, d'abord : Le thème se perd.",
            "To review. The reviewer asks for 2 fixes, first: Le thème se perd.",
        ]
    );
    let shorts = review(fix, &["Le thème se perd"]).both(|row, scene| sentence(row, scene).short);
    assert_eq!(
        shorts,
        [
            "À relire. La revue demande une correction.",
            "To review. The review asks for a fix."
        ]
    );
    assert_eq!(
        review(VerdictKind::Approved, &[]).says(),
        [
            "À relire. Le relecteur approuve. Le menu marche au clavier.",
            "To review. The reviewer approves. Le menu marche au clavier.",
        ]
    );
}

#[test]
fn then_an_alert_with_what_shows_it() {
    let cases = [
        (
            circles(CirclesCause::SameCheck, 4, "lit un ticket"),
            "Tourne en rond : le même test échoue depuis 4 essais, « lit un ticket ».",
            "Going in circles: the same test has failed 4 times, “lit un ticket”.",
        ),
        (
            circles(CirclesCause::SameCheck, 3, "cargo clippy"),
            "Tourne en rond : le même contrôle échoue depuis 3 essais, « cargo clippy ».",
            "Going in circles: the same check has failed 3 times, “cargo clippy”.",
        ),
        (
            circles(CirclesCause::SameFile, 5, "src/ticket.rs"),
            "Tourne en rond : src/ticket.rs a été modifié 5 fois, avec des échecs entre-temps.",
            "Going in circles: src/ticket.rs was changed 5 times, with failures in between.",
        ),
        (
            circles(CirclesCause::Compactions, 2, ""),
            "Tourne en rond : l'agent a résumé sa conversation 2 fois, sans résultat nouveau.",
            "Going in circles: the agent summed up its conversation 2 times, with no new result.",
        ),
        (
            stuck(StallRule::GoesInCircles, StallDetails::default()),
            "Tourne en rond : l'agent travaille sans résultat nouveau.",
            "Going in circles: the agent works with no new result.",
        ),
    ];
    for (body, fr, en) in cases {
        let one = full().asks(body);
        assert_eq!(one.says(), [fr, en]);
        let say = one.say();
        assert_eq!((say.kind, say.mood), (SayKind::Alert, Mood::Alert));
        assert!(say.lead.is_some() && say.quoted.is_none());
    }
}

#[test]
fn the_circles_come_before_the_other_alerts() {
    let minutes = |minutes| StallDetails {
        minutes: Some(minutes),
        ..StallDetails::default()
    };
    let one = full().asks(stuck(StallRule::NoProgress, minutes(25)));
    let say = one.say();
    assert_eq!((say.kind, say.mood), (SayKind::Alert, Mood::Alert));
    assert!(say.text.contains("25"), "{}", say.text);
    let one = one.asks(circles(CirclesCause::SameCheck, 4, ""));
    let shorts = one.both(|row, scene| sentence(row, scene).short);
    assert_eq!(
        shorts,
        [
            "Tourne en rond : même test, 4 essais",
            "Going in circles: same test, 4 tries"
        ]
    );
}

#[test]
fn then_a_wait_when_nobody_works() {
    let mut one = full();
    one.glance().agents = vec![waits("dev", "Dev", WaitReason::Quota)];
    let quota = [
        "Le crédit est épuisé. Réessaie quand il revient, ou change de compte.",
        "The credit is used up. Try again when it is back, or change account.",
    ];
    assert_eq!(one.says(), quota);
    assert_eq!(
        (one.say().kind, one.say().mood),
        (SayKind::Wait, Mood::Plain)
    );
    // Another agent works: the wait of one is not the state of the task.
    one.glance().agents.push(agent("lot-2", "Lot 2"));
    assert_eq!(one.say().kind, SayKind::Result);

    assert_eq!(full().idle(ExecutionStatus::PausedQuota).says(), quota);
    assert_eq!(
        full().idle(ExecutionStatus::Paused).says(),
        [
            "En pause, personne n'y travaille.",
            "Paused, nobody works on it."
        ]
    );
    let mut queued = full();
    queued.glance().agents[0].status = AgentRunStatus::Queued;
    assert_eq!(queued.say().kind, SayKind::Wait);
}

#[test]
fn a_planned_start_and_a_task_to_wait_for_are_waits() {
    let data = data();
    let find = |id: &str| data.tasks.iter().find(|t| t.id.as_str() == id).unwrap();
    let mut one = One::running();
    one.task = find("t-trans").clone();
    let say = one.say();
    assert_eq!(say.kind, SayKind::Wait);
    assert!(say.text.ends_with('.'), "{}", say.text);
}

#[test]
fn forgotten_points_say_why_nobody_takes_them() {
    let mut one = full().idle(ExecutionStatus::Interrupted);
    one.glance().points.todo = 2;
    assert_eq!(
        one.says(),
        [
            "2 points oubliés · arrêtée, personne n'y travaille",
            "2 forgotten points · stopped, nobody works on it"
        ]
    );
    assert_eq!(
        (one.say().kind, one.say().mood),
        (SayKind::Wait, Mood::Yours)
    );
    one.glance().points.todo = 1;
    let mut one = one.idle(ExecutionStatus::Paused);
    assert_eq!(
        one.says(),
        [
            "1 point oublié · en pause, personne n'y travaille",
            "1 forgotten point · paused, nobody works on it"
        ]
    );
    // Finished with a point left: it is over for everybody, but not for this point.
    one = one.idle(ExecutionStatus::Succeeded);
    assert_eq!(
        one.says(),
        [
            "1 point oublié · personne n'y travaille",
            "1 forgotten point · nobody works on it"
        ]
    );
}

#[test]
fn a_task_that_stopped_says_it_whatever_it_obtained() {
    for (status, mood) in [
        (ExecutionStatus::Failed, Mood::Alert),
        (ExecutionStatus::Interrupted, Mood::Yours),
        (ExecutionStatus::WaitingReview, Mood::Yours),
    ] {
        let say = full().idle(status).say();
        assert_eq!((say.kind, say.mood), (SayKind::State, mood), "{status:?}");
    }
}

#[test]
fn then_the_last_result() {
    let mut one = full();
    assert_eq!(
        one.says(),
        [
            "212 tests réussis, après la dernière modification.",
            "212 tests passed, after the last change."
        ]
    );
    assert_eq!(
        (one.say().kind, one.say().mood),
        (SayKind::Result, Mood::Good)
    );

    one.glance().facts = vec![fact(FactKind::TestsFailed { failed: Some(2) }, 9)];
    assert_eq!(
        one.says(),
        [
            "Les tests repassent au vert : 212 réussis, après la dernière modification.",
            "The tests pass again: 212 passed, after the last change."
        ]
    );
    one.glance().tests = Some(failed(1, 213, 2));
    assert_eq!(
        one.says(),
        ["1 test échoue sur 213.", "1 test fails out of 213."]
    );
    assert_eq!(one.say().mood, Mood::Plain);
    one.glance().tests = Some(failed(3, 418, 2));
    assert_eq!(
        one.says(),
        ["3 tests échouent sur 418.", "3 tests fail out of 418."]
    );
}

#[test]
fn a_test_older_than_the_last_change_proves_nothing() {
    let mut one = full();
    one.glance().tests.as_mut().unwrap().changes_since = 3;
    let say = one.say();
    assert_eq!(say.kind, SayKind::Said);
}

#[test]
fn a_check_without_a_count_goes_by_its_name() {
    let mut one = full();
    let tests = one.glance().tests.as_mut().unwrap();
    (tests.count, tests.name) = (None, Some("lint".into()));
    assert_eq!(
        one.says(),
        [
            "Contrôle « lint » réussi, après la dernière modification.",
            "Check “lint” passed, after the last change."
        ]
    );
}

#[test]
fn a_point_handled_after_the_tests_is_the_result() {
    let mut one = full();
    let point = FactKind::PointDone {
        number: 14,
        text: "Le contraste des boutons".into(),
    };
    one.glance().facts = vec![fact(point.clone(), 1)];
    assert_eq!(
        one.says(),
        [
            "Point 14 fini par l'agent : Le contraste des boutons.",
            "Point 14 finished by the agent: Le contraste des boutons."
        ]
    );
    // Before them, the tests are fresher.
    one.glance().facts = vec![fact(point, 5)];
    assert!(one.says()[0].starts_with("212 tests"));
}

#[test]
fn the_agent_speaks_when_it_is_more_than_ten_minutes_fresher() {
    let mut one = full();
    one.glance().tests = Some(passed(212, 11));
    assert_eq!(one.say().kind, SayKind::Result);
    one.glance().tests = Some(passed(212, 12));
    let say = one.say();
    assert_eq!((say.kind, say.mood), (SayKind::Said, Mood::Plain));
    assert_eq!(one.says(), [format!("« {LEFT} »"), format!("“{LEFT}”")]);
    let who = one.both(|row, scene| sentence(row, scene).quoted.unwrap().words);
    assert_eq!(who, ["Dev, il y a 1 min", "Dev, 1 min ago"]);
}

#[test]
fn the_last_words_of_an_agent_that_left_say_so() {
    let mut one = full().idle(ExecutionStatus::Succeeded);
    one.glance().said = Some(said("Le menu répond au clavier.", 96));
    let say = one.say();
    assert_eq!(say.kind, SayKind::Said);
    assert_eq!(
        one.both(|row, scene| sentence(row, scene).quoted.unwrap().words),
        [
            "Dernière phrase de Dev, à 10 h 24",
            "Last words of Dev, at 10:24"
        ]
    );
    one.glance().said.as_mut().unwrap().label = None;
    assert_eq!(one.say().quoted.unwrap().who, "Dev");
}

#[test]
fn then_what_the_agent_does_now() {
    let mut one = full();
    (one.glance().said, one.glance().tests) = (None, None);
    assert_eq!(
        one.says(),
        [
            "Modifie board.rs depuis 3 min",
            "Changes board.rs, for 3 min now"
        ]
    );
    assert_eq!(one.say().kind, SayKind::Action);
    // Under one minute, the time is not worth a word.
    let now = one.now;
    one.glance().action.as_mut().unwrap().started_at = now;
    assert_eq!(one.says(), ["Modifie board.rs", "Changes board.rs"]);

    let cases = [
        (
            "Bash",
            Activity::Unknown,
            "cargo test --workspace",
            "Lance les tests",
            "Runs the tests",
        ),
        (
            "Bash",
            Activity::Unknown,
            "ls -la",
            "Lance une commande",
            "Runs a command",
        ),
        (
            "Read",
            Activity::Exploring,
            "src/a/b.rs",
            "Lit b.rs",
            "Reads b.rs",
        ),
        (
            "Grep",
            Activity::Exploring,
            "fn main",
            "Cherche dans le code",
            "Searches the code",
        ),
        (
            "WebSearch",
            Activity::Exploring,
            "jiff",
            "Cherche sur internet",
            "Searches the internet",
        ),
        (
            "Write",
            Activity::Editing,
            "",
            "Modifie un fichier",
            "Changes a file",
        ),
        (
            "run_check",
            Activity::Checking,
            "lint",
            "Lance le contrôle « lint »",
            "Runs the check “lint”",
        ),
        (
            "run_check",
            Activity::Checking,
            "Tests",
            "Lance les tests",
            "Runs the tests",
        ),
    ];
    for (tool, activity, target, fr, en) in cases {
        one.glance().action = Some(action(tool, activity, target, 0));
        assert_eq!(one.says(), [fr, en], "{tool} {target}");
    }
    // Its own words for the command come before ours.
    one.glance().action.as_mut().unwrap().purpose = Some("Compter les écrans.".into());
    assert_eq!(one.say().text, "Compter les écrans");
}

#[test]
fn with_nothing_known_the_state_and_no_guess() {
    let mut one = One::running();
    assert_eq!(one.say().kind, SayKind::State);
    // An older service sends no glance: the sentence of the Board stays.
    one.task.glance = Default::default();
    one.task.agents = 2;
    one.on(|row, scene| {
        let say = sentence(row, scene);
        assert_eq!((say.kind, say.mood), (SayKind::State, Mood::Plain));
        assert!(say.text.starts_with(row.sentence.trim_end_matches('.')));
        assert!(
            chips(row, scene, say.kind)
                .iter()
                .all(|c| c.kind == ChipKind::AtWork)
        );
    });
}

#[test]
fn a_sentence_starts_and_ends_like_one() {
    use crate::board::sentence::full_stop;
    assert_eq!(full_stop("Attend « Dates »"), "Attend « Dates ».");
    assert_eq!(full_stop("Il dit « Fini. »"), "Il dit « Fini. »");
    assert_eq!(full_stop("Encore ?"), "Encore ?");
    let mut one = full().idle(ExecutionStatus::Failed);
    one.glance().said = None;
    let text = one.say().text;
    assert!(text.starts_with(char::is_uppercase), "{text}");
}

#[test]
fn a_cancelled_or_closed_task_only_says_that() {
    let mut one = full().idle(ExecutionStatus::Cancelled);
    one.task.column = KanbanColumn::Cancelled;
    assert_eq!(one.say().text, tr("ui.board.say.cancelled"));
    let mut one = full().idle(ExecutionStatus::Succeeded);
    one.glance().plans = vec![plan(PlanKind::Plan, 2, 2)];
    one.task.closed_at = Some(ago(1));
    assert_eq!(one.say().text, tr("ui.board.say.closed"));
}

#[test]
fn a_check_does_not_speak_of_a_change_when_no_file_changed() {
    let mut one = One::running();
    one.glance().said = None;
    one.glance().tests = Some(passed(212, 2));
    let said = |one: &One| one.both(|row, _| last_result(&row.task.glance).unwrap().1.text);
    one.glance().files = Some(FileCount {
        count: 0,
        exact: true,
        at: noon(),
    });
    assert_eq!(said(&one), ["212 tests réussis.", "212 tests passed."]);
    // Not sure that nothing changed: the usual words.
    one.glance().files = None;
    assert!(said(&one)[1].ends_with("after the last change."));
}

const DONE: &str = "Le menu répond au clavier";

fn report(minutes: i64, changes_since: u32) -> DocumentName {
    DocumentName {
        version: 1,
        execution: None,
        conclusion: String::new(),
        name: "bilan".into(),
        title: "Bilan".into(),
        published_at: Some(ago(minutes)),
        report: Some(ReportBrief {
            summary: DONE.into(),
            unread: true,
            changes_since,
        }),
    }
}

#[test]
fn the_report_speaks_for_the_agent_once_nobody_works() {
    let mut one = full().idle(ExecutionStatus::Succeeded);
    one.glance().said = Some(said("Voilà.", 95));
    one.task.document_names = vec![report(96, 0)];
    assert_eq!(one.says(), [format!("{DONE}."), format!("{DONE}.")]);
    let by = |one: &One| one.both(|row, scene| sentence(row, scene).quoted.unwrap().words);
    assert_eq!(by(&one), ["Bilan, à 10 h 24", "Report, at 10:24"]);
    one.task.document_names = vec![report(96, 3)];
    assert!(by(&one)[1].ends_with("3 files changed since"));
    // It answered something else since: that is what is new.
    one.glance().said = Some(said("Voilà.", 40));
    assert!(one.says()[0].contains("Voilà"));
}

#[test]
fn the_report_does_not_speak_for_an_agent_at_work() {
    let mut one = full();
    one.glance().tests = None;
    one.task.document_names = vec![report(2, 0)];
    assert!(one.says()[0].contains(LEFT));
}

#[test]
fn a_review_gives_the_conclusion_of_the_report_once() {
    let body = DecisionBody::DiffReview {
        summary: "Voilà.".into(),
        files: 2,
        last_step: true,
        unchanged: false,
        verdict: None,
    };
    let mut one = full().idle(ExecutionStatus::WaitingReview).asks(body);
    one.task.document_names = vec![report(2, 0)];
    let say = one.say().whole();
    assert!(say.contains(DONE) && !say.contains("Voilà"), "{say}");
    assert_eq!(
        one.on(|row, scene| crate::board::phone::stands(row, scene).say),
        None
    );
}

#[test]
fn unchanged_review_uses_the_matching_audit_even_when_another_run_published_later() {
    let mut one = full()
        .idle(ExecutionStatus::WaitingReview)
        .asks(DecisionBody::DiffReview {
            summary: "diff".into(),
            files: 0,
            last_step: true,
            unchanged: true,
            verdict: None,
        });
    let mut audit = report(5, 0);
    audit.report = None;
    audit.conclusion = DONE.into();
    audit.execution = Some(one.inbox[0].execution.clone());
    let mut other = report(1, 0);
    other.name = "other".into();
    other.execution = Some("older".into());
    other.report.as_mut().unwrap().summary = "Wrong".into();
    one.task.document_names = vec![other, audit];
    assert_eq!(one.say().short, DONE);
    one.on(|row, _| {
        let blocks = crate::board::synthesis::sources(&row.task, row.decision.as_ref());
        assert!(blocks[1].previous);
        assert_eq!(serde_json::to_value(&blocks).unwrap()[0]["version"], 1);
        assert!(
            crate::task_preview::task_preview(row, |_| String::new())
                .description
                .is_none()
        );
    });
}

#[test]
fn an_empty_report_description_keeps_the_report_first_and_the_audit_as_evidence() {
    let mut one = full()
        .idle(ExecutionStatus::WaitingReview)
        .asks(DecisionBody::DiffReview {
            summary: String::new(),
            files: 0,
            last_step: true,
            unchanged: true,
            verdict: None,
        });
    let run = one.inbox[0].execution.clone();
    one.task.latest_execution = Some(run.clone());
    one.task.glance.files = None;
    let mut summary = report(1, 0);
    summary.execution = Some(run.clone());
    summary.report.as_mut().unwrap().summary.clear();
    let mut audit = report(2, 0);
    audit.name = "audit".into();
    audit.execution = Some(run);
    audit.report = None;
    audit.conclusion = DONE.into();
    one.task.document_names = vec![audit, summary];
    assert_eq!(one.say().short, DONE);
    let reading =
        |one: &One| crate::board::synthesis::reading(&one.task, one.inbox.first()).is_some();
    assert!(reading(&one));
    one.task.glance.questions.count = 2;
    one.on(|row, _| {
        assert_eq!(row.to_decide(), 2);
        assert!(!is_held_by_you(row));
    });
    let changes = |one: &mut One, n| {
        one.task.document_names[1]
            .report
            .as_mut()
            .unwrap()
            .changes_since = n
    };
    changes(&mut one, 1);
    assert!(!reading(&one));
    changes(&mut one, 0);
    assert_eq!(
        crate::board::synthesis::sources(&one.task, one.inbox.first())[0].document,
        "bilan"
    );
    one.task.document_names[1].execution = Some("old".into());
    assert!(!reading(&one));
    one.task.document_names[1].execution = one.task.latest_execution.clone();
    one.inbox[0].agent_at_work = true;
    assert!(!reading(&one));
}

#[test]
fn ten_tasks_with_and_without_a_concierge() {
    let mut tasks = Vec::new();
    for index in 0..10 {
        let mut one = match index {
            0 | 1 => full().asks(question("Which date format?")),
            2..=4 => full()
                .idle(ExecutionStatus::WaitingReview)
                .asks(DecisionBody::DiffReview {
                    summary: "diff".into(),
                    files: 0,
                    last_step: true,
                    unchanged: true,
                    verdict: None,
                }),
            _ => full(),
        };
        one.task.id = format!("sample-{index}").into();
        for d in &mut one.inbox {
            d.task = one.task.id.clone();
        }
        if index == 3 {
            one.glance().tests.as_mut().unwrap().changes_since = 2;
        }
        one.task.document_names = vec![report(2, 0)];
        tasks.push(one);
    }
    let _warm = tasks[0].say();
    for edited in [false, true] {
        if edited {
            for one in &mut tasks {
                one.task.edition = serde_json::from_value(serde_json::json!({
                    "revision":1,
                    "blocks":[{"id":"summary","block":{
                        "type":"conclusion","markdown":"Recommendation","refs":["bilan@1"]
                    }}]
                }))
                .unwrap();
            }
        }
        // Simulate triage using only the signals visible on the board.
        let mut groups = [0; 3];
        let start = std::time::Instant::now();
        for (index, one) in tasks.iter_mut().enumerate() {
            one.on(|row, scene| {
                let p = preview(row, scene);
                assert_eq!(p.sources[0].version, Some(1));
                assert_eq!(p.sources[0].document, "bilan");
                if index < 2 {
                    assert!(p.say.text.contains("date format"));
                    assert!(p.parallel.is_some());
                }
                if (2..=4).contains(&index) {
                    assert_eq!(p.say.short, if edited { "Recommendation" } else { DONE });
                }
                assert_eq!(p.warning.is_some(), index == 3);
                let group = match (p.warning.is_some(), p.request.is_some()) {
                    (true, _) => 0,
                    (_, true) => 1,
                    _ => 2,
                };
                groups[group] += 1;
            });
        }
        eprintln!(
            "10 simulated projections edited={edited} {groups:?} {:?}",
            start.elapsed()
        );
        assert_eq!(groups, [1, 4, 5]);
    }
    tasks[2].task.document_names[0].version = 2;
    assert_eq!(tasks[2].say().short, DONE);
}
