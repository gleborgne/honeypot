//! "Since your last visit", the filters of the list, and a Board of 20 tasks.

use honeypot_client::board::Scheduled;
use honeypot_client::{CirclesCause, VisitClient};
use honeypot_core::projection::{FactKind, PlanKind, WaitReason};
use honeypot_core::{ExecutionStatus, Visit};

use super::sample::*;
use super::*;

fn count(filter: Filter, one: &One, visit: &Visit) -> usize {
    one.on(|row, scene| filter.count(row, scene, Some(visit)))
}

#[test]
fn a_request_is_new_after_the_mark_until_the_task_is_opened() {
    // Asked 3 minutes ago.
    let one = One::running().asks(question("Oui ?"));
    assert_eq!(count(Filter::Decisions, &one, &visit(2)), 0);
    let mut seen = visit(30);
    assert_eq!(count(Filter::Decisions, &one, &seen), 1);
    assert!(one.on(|row, scene| is_new(row, scene, Some(&seen))));
    seen.opened.insert(one.task.id.clone(), ago(1));
    assert_eq!(count(Filter::Decisions, &one, &seen), 0);
    assert!(!one.on(|row, scene| is_new(row, scene, Some(&seen))));
    // No mark at all: nothing can be called new.
    assert!(!one.on(|row, scene| is_new(row, scene, None)));
}

#[test]
fn a_request_of_the_last_minute_is_seen_once_the_mark_is_put_after_it() {
    let mut one = One::running().asks(question("Oui ?"));
    one.glance().agents.clear();
    one.task.agents = 0;
    one.inbox[0].minutes_ago = 0;
    let asked = noon() - jiff::SignedDuration::from_secs(40);
    one.inbox[0].asked_at = Some(asked);
    let marked = |after: i64| Visit::starting(asked + jiff::SignedDuration::from_secs(after));
    assert_eq!(count(Filter::Decisions, &one, &marked(-5)), 1);
    assert_eq!(count(Filter::Decisions, &one, &marked(20)), 0);
    assert_eq!(one.on(|row, _| row.when.clone()), "40 s");
}

#[test]
fn finished_counts_what_ended_well_since_the_mark() {
    // Written 1 minute ago.
    let one = One::running().idle(ExecutionStatus::Succeeded);
    assert_eq!(count(Filter::Finished, &one, &visit(30)), 1);
    assert_eq!(count(Filter::Finished, &one, &visit(0)), 0);
    let given_up = One::running().idle(ExecutionStatus::Cancelled);
    assert_eq!(count(Filter::Finished, &given_up, &visit(30)), 0);
    assert_eq!(count(Filter::Finished, &One::running(), &visit(30)), 0);
}

#[test]
fn a_forgotten_point_is_one_to_do_that_nobody_will_take() {
    let forgotten = |one: &One| one.on(|row, _| forgotten_points(row));
    let with = |status| {
        let mut one = One::running().idle(status);
        (one.glance().points.todo, one.glance().points.to_check) = (2, 1);
        one
    };
    for status in [
        ExecutionStatus::Interrupted,
        ExecutionStatus::Failed,
        ExecutionStatus::Paused,
        ExecutionStatus::Succeeded,
    ] {
        assert_eq!(forgotten(&with(status)), 2, "{status:?}");
    }
    // It will go on by itself, or the human is asked: nothing is forgotten.
    assert_eq!(forgotten(&with(ExecutionStatus::Queued)), 0);
    assert_eq!(forgotten(&with(ExecutionStatus::PausedQuota)), 0);
    assert_eq!(forgotten(&with(ExecutionStatus::Cancelled)), 0);
    assert_eq!(
        forgotten(&with(ExecutionStatus::Running).asks(question("Oui ?"))),
        0
    );
    let mut works = with(ExecutionStatus::Running);
    works.glance().agents = vec![agent("dev", "Dev")];
    assert_eq!(forgotten(&works), 0);
    works.glance().agents = vec![waits("dev", "Dev", WaitReason::Children)];
    assert_eq!(forgotten(&works), 0);
    // An agent that waits for a message will not take them alone.
    works.glance().agents = vec![waits("dev", "Dev", WaitReason::Message)];
    assert_eq!(forgotten(&works), 2);
    // A closed task is put away with its points.
    let mut closed = with(ExecutionStatus::Succeeded);
    closed.task.closed_at = Some(ago(1));
    assert_eq!(forgotten(&closed), 0);
    assert_eq!(count(Filter::PointsToCheck, &closed, &visit(30)), 0);
}

#[test]
fn blocked_is_what_waits_for_something_else_than_you() {
    let blocked = |one: &One| count(Filter::Blocked, one, &visit(30)) == 1;
    assert!(!blocked(&One::running()));
    assert!(blocked(&One::running().asks(circles(
        CirclesCause::SameCheck,
        4,
        ""
    ))));
    assert!(blocked(&One::running().idle(ExecutionStatus::PausedQuota)));
    assert!(!blocked(&One::running().idle(ExecutionStatus::Interrupted)));
    // A start at a chosen hour holds nothing; one that waits for another task does.
    let mut planned = One::running().idle(ExecutionStatus::Queued);
    planned.task.status = None;
    planned.task.scheduled = Some(Scheduled { at: noon() });
    planned.task.blocked = false;
    assert!(!blocked(&planned));
    planned.task.blocked = true;
    assert!(blocked(&planned));
}

#[test]
fn the_title_of_a_filter_says_what_it_keeps() {
    let now = noon();
    let title =
        |filter: Filter, count, minutes| both(|| filter.title(count, Some(&visit(minutes)), now));
    assert_eq!(
        title(Filter::Finished, 2, 24 * 60),
        [
            "2 tâches finies depuis hier",
            "2 tasks finished since yesterday"
        ]
    );
    assert_eq!(
        title(Filter::Finished, 1, 60),
        [
            "1 tâche finie depuis 11 h 00",
            "1 task finished since 11:00"
        ]
    );
    assert_eq!(
        title(Filter::Decisions, 3, 5 * 24 * 60),
        [
            "3 tâches à décider depuis ta dernière visite",
            "3 tasks to decide since your last visit"
        ]
    );
    // These are here, new or not.
    assert_eq!(
        title(Filter::Blocked, 3, 60),
        ["3 tâches bloquées", "3 blocked tasks"]
    );
    assert_eq!(
        title(Filter::Blocked, 0, 60),
        ["Aucune tâche bloquée", "No blocked task"]
    );
    for filter in Filter::LIST {
        assert!(
            both(|| filter.label())
                .iter()
                .all(|l| !l.starts_with("ui."))
        );
    }
}

/// 20 tasks: 4 of each kind.
fn twenty() -> (Vec<BoardTask>, Vec<Decision>) {
    let (mut tasks, mut inbox) = (Vec::new(), Vec::new());
    for ix in 0..20 {
        let mut one = match ix % 5 {
            0 => One::running()
                .idle(ExecutionStatus::Running)
                .asks(question("Oui ?")),
            1 => One::running().asks(question("Et ça ?")),
            2 => One::running().asks(circles(CirclesCause::SameCheck, 4, "")),
            3 => One::running().idle(ExecutionStatus::Interrupted),
            _ => One::running().idle(ExecutionStatus::Succeeded),
        };
        let glance = one.glance();
        glance.plans = vec![plan(PlanKind::Plan, ix % 6, 6)];
        glance.said = Some(said("Je continue.", 4));
        glance.points.todo = 1;
        glance.points.to_check = 2;
        glance.facts = vec![fact(
            FactKind::StepDone {
                text: "Lire".into(),
            },
            9,
        )];
        one.task.id = format!("task-{ix}").as_str().into();
        for decision in &mut one.inbox {
            decision.task = one.task.id.clone();
        }
        tasks.push(one.task);
        inbox.extend(one.inbox);
    }
    (tasks, inbox)
}

#[test]
fn a_board_of_twenty_tasks_counts_each_thing_once() {
    let (tasks, inbox) = twenty();
    let scene = Scene {
        tasks: &tasks,
        cards: &[],
        inbox: &inbox,
        now: noon(),
    };
    let board = scene.board(None);
    let groups = [Group::YourTurn, Group::Moving, Group::DoneToday];
    assert_eq!(groups.map(|g| board.rows(g).len()), [8, 8, 4]);
    // The stuck ones first among those that move.
    assert!(board.moving[..4].iter().all(|r| r.tone == Tone::Alert));

    let visit = visit(30);
    let told = both(|| since(&board, &scene, Some(&visit)));
    let texts = |items: &[SinceItem]| items.iter().map(|i| i.text.clone()).collect::<Vec<_>>();
    assert_eq!(told[0].when.as_deref(), Some("11 h 30"));
    assert_eq!(texts(&told[0].news), ["8 tâches à décider", "4 finies"]);
    assert_eq!(texts(&told[1].news), ["8 tasks to decide", "4 finished"]);
    assert_eq!(
        texts(&told[0].standing),
        [
            "4 tournent en rond",
            "40 points à vérifier",
            "8 points oubliés"
        ]
    );
    assert_eq!(
        texts(&told[1].standing),
        [
            "4 going in circles",
            "40 points to review",
            "8 forgotten points"
        ]
    );
    assert!(!told[0].is_quiet());
    // A click on a count shows its tasks, and no other one.
    for item in told[0].news.iter().chain(&told[0].standing) {
        for task in &tasks {
            let row = board.find(&task.id).unwrap();
            let keeps = item.filter.keeps(row, &scene, Some(&visit));
            assert_eq!(keeps, item.tasks.contains(&task.id), "{}", item.text);
        }
    }

    // Everything seen: nothing new, and what must still be looked at stays.
    let quiet = since(&board, &scene, Some(&Visit::starting(noon())));
    assert!(quiet.is_quiet());
    assert_eq!(quiet.standing.len(), 3);
    // An older service keeps no mark: not "nothing new", only nothing to say.
    let unknown = since(&board, &scene, None);
    assert!(!unknown.is_quiet() && unknown.when.is_none() && unknown.news.is_empty());

    for (tag, row) in ["fr", "en"].iter().flat_map(|tag| {
        let rows = Group::ALL.into_iter().flat_map(|g| board.rows(g));
        rows.map(move |row| (tag, row))
    }) {
        let _here = honeypot_i18n::use_locale_here(tag);
        let say = sentence(row, &scene);
        assert!(!say.whole().trim().is_empty() && !say.short.trim().is_empty());
        assert!(!say.whole().contains("ui."), "{}", say.whole());
        assert_eq!(measure(row).unwrap().segments.len(), 6);
    }
}

/// The five things to find in ten seconds on the demo.
#[test]
fn the_demo_answers_the_questions_of_the_human() {
    let _fr = honeypot_i18n::use_locale_here("fr");
    let data = data();
    let visit = MockClient::new().visit().unwrap().unwrap();
    let scene = Scene {
        tasks: &data.tasks,
        cards: &data.cards,
        inbox: &data.inbox,
        now: Timestamp::now(),
    };
    let board = scene.board(None);
    let row = |id: &str| board.find(&TaskId::from(id)).unwrap();
    let say = |id: &str| sentence(row(id), &scene);
    // What waits for me, and why.
    for id in ["t-dates", "t-csv", "t-schema", "t-theme", "t-cache"] {
        assert_eq!(row(id).group, Group::YourTurn, "{id}");
        assert_eq!(say(id).kind, SayKind::Decision, "{id}");
    }
    assert_eq!(
        (say("t-perf").kind, say("t-perf").mood),
        (SayKind::State, Mood::Alert)
    );
    // It asks, but its agents go on.
    assert_eq!(row("t-vague").group, Group::Moving);
    let vague = chips(row("t-vague"), &scene, say("t-vague").kind);
    assert_eq!(vague[0].text, "2 à décider");
    // What goes wrong.
    assert_eq!(board.moving[0].task.id.as_str(), "t-azure");
    assert_eq!(say("t-azure").lead.as_deref(), Some("Tourne en rond :"));
    // Its second agent waits for a slot, the first one works.
    assert_eq!(row("t-mails").group, Group::Moving);
    assert_eq!(say("t-mails").mood, Mood::Good);
    assert_eq!(say("t-docs").kind, SayKind::Wait);
    // What was left behind.
    let since = since(&board, &scene, Some(&visit));
    let forgotten = since.standing.last().unwrap();
    assert_eq!(forgotten.tasks, [TaskId::from("t-sync")]);
    // What is over since yesterday.
    let finished = since.news.iter().find(|i| i.filter == Filter::Finished);
    assert_eq!(finished.unwrap().count, 2);
}

#[test]
fn a_filter_keeps_its_tasks_and_leaves_the_drawer_whole() {
    let (mut tasks, inbox) = twenty();
    // Two tasks set aside, one of them with something to look at.
    for (ix, points) in [(4, 0), (9, 2)] {
        tasks[ix].closed_at = None;
        tasks[ix].column = honeypot_core::KanbanColumn::Todo;
        tasks[ix].status = None;
        tasks[ix].glance.points.to_check = points;
        tasks[ix].glance.points.todo = 0;
    }
    let scene = Scene {
        tasks: &tasks,
        cards: &[],
        inbox: &inbox,
        now: noon(),
    };
    let visit = visit(30);
    let board = scene.board(None);
    assert_eq!(board.later.len(), 2);

    let finished = Filter::Finished.only(board.clone(), &scene, Some(&visit));
    assert_eq!(finished.done_today.len(), 2);
    assert!(finished.your_turn.is_empty() && finished.moving.is_empty());
    assert_eq!(finished.later.len(), 2);

    let to_check = Filter::PointsToCheck.only(board.clone(), &scene, Some(&visit));
    let count: usize = [
        Group::YourTurn,
        Group::Moving,
        Group::Waiting,
        Group::DoneToday,
    ]
    .map(|group| to_check.rows(group).len())
    .iter()
    .sum();
    let item = Filter::PointsToCheck
        .item(&board, &scene, Some(&visit))
        .unwrap();
    assert_eq!(count, item.tasks.len());
    assert_eq!(to_check.waiting[0].task.id, tasks[9].id);
}

#[test]
fn a_task_renamed_once_finished_did_not_finish_again() {
    let mut one = One::running().idle(ExecutionStatus::Succeeded);
    one.task.column = KanbanColumn::Done;
    one.task.ended_at = Some(ago(120));
    one.task.updated_at = ago(1);
    let news = one.on(|row, scene| Filter::Finished.count(row, scene, Some(&visit(60))));
    assert_eq!(news, 0);
    assert_eq!(
        one.on(|row, scene| Filter::Finished.count(row, scene, Some(&visit(180)))),
        1
    );
    assert_eq!(one.on(|row, _| row.group), Group::DoneToday);
}
