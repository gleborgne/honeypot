//! The squares of the steps, and the colour of the head of a task.

use honeypot_client::board::Doing as DoingNow;
use honeypot_core::projection::{PlanKind, PointView, WaitReason};
use honeypot_core::{Actor, ExecutionStatus, ItemEntry, ItemStatus, PlanStatus, PlanStep};

use super::sample::*;
use super::*;
use honeypot_core::projection::TaskPoint;

fn shown(one: &One) -> [Vec<StepSquare>; 2] {
    one.both(|row, _| squares(row, &measure(row).expect("a measure")))
}

fn states(one: &One) -> Vec<StepState> {
    shown(one)[0].iter().map(|square| square.state).collect()
}

#[test]
fn one_square_for_each_step_says_which_one_it_is() {
    use StepState::{Added, Doing, Done, Todo};
    let mut one = One::running();
    let mut grown = plan(PlanKind::Plan, 1, 4);
    grown.added = 1;
    one.glance().plans = vec![grown];
    assert_eq!(states(&one), [Done, Doing, Todo, Added]);
    let [fr, en] = shown(&one);
    assert_eq!(fr[0].tip[0], "Étape 1 sur 4, fait");
    assert_eq!(en[3].tip[0], "Step 4 of 4, to do, added on the way");
    // An audit counts points.
    one.glance().plans = vec![plan(PlanKind::Audit, 1, 2)];
    assert_eq!(shown(&one)[0][0].tip, ["Point 1 sur 2, fait"]);
}

#[test]
fn a_listed_step_has_its_title_and_its_own_state() {
    use StepState::{Asks, Doing, Done, Failed, Todo};
    let mut one = One::running();
    one.glance().plans = vec![plan(PlanKind::Plan, 1, 3)];
    let step = |title: &str, status| PlanStep {
        result: None,
        title: title.into(),
        status,
    };
    one.task.progress = Some(TaskProgress {
        done: 1,
        total: 3,
        current: Some("Écrire".into()),
        steps: vec![
            step("Lire", PlanStatus::Pending),
            step("Écrire", PlanStatus::InProgress),
            step("Tester", PlanStatus::Completed),
        ],
    });
    one.task.doing = Some(DoingNow {
        execution: "e1".into(),
        agent: "dev".into(),
        text: "Modifie menu.tsx".into(),
    });
    assert_eq!(states(&one), [Todo, Doing, Done]);
    assert_eq!(
        shown(&one)[0][1].tip,
        ["Étape 2 sur 3, en cours", "Écrire", "Modifie menu.tsx"]
    );
    // The only step in progress is the one that asks.
    let asks = one.asks(question("Quel format ?"));
    assert_eq!(states(&asks), [Todo, Asks, Done]);
    let mut failed = asks.idle(ExecutionStatus::Failed);
    failed.inbox.clear();
    assert_eq!(states(&failed), [Todo, Failed, Done]);
}

#[test]
fn several_steps_in_progress_never_say_which_one_asks() {
    use StepState::{Doing, Todo};
    let mut one = One::running();
    let mut wide = plan(PlanKind::Plan, 0, 3);
    wide.doing = 2;
    one.glance().plans = vec![wide];
    let asks = one.asks(question("Quel format ?"));
    assert_eq!(states(&asks), [Doing, Doing, Todo]);
}

#[test]
fn the_head_is_yellow_blue_or_quiet() {
    let tone = |one: &One| one.on(|row, _| head_tone(row));
    assert_eq!(tone(&One::running()), HeadTone::Going);
    let mut held = One::running().asks(question("Quel format ?"));
    held.glance().agents = vec![waits("dev", "Dev", WaitReason::Human)];
    assert_eq!(tone(&held), HeadTone::Yours);
    assert_eq!(
        tone(&One::running().idle(ExecutionStatus::Succeeded)),
        HeadTone::Quiet
    );
}

#[test]
fn a_step_tells_its_result_and_a_point_what_was_asked_and_answered() {
    let mut one = One::running();
    one.glance().plans = vec![plan(PlanKind::Plan, 1, 1)];
    one.task.progress = Some(TaskProgress {
        done: 1,
        total: 1,
        current: None,
        steps: vec![PlanStep {
            title: "Tester".into(),
            status: PlanStatus::Completed,
            result: Some("246 tests passés".into()),
        }],
    });
    let result = shown(&one)[0][0].detail.result.clone();
    assert_eq!(result.as_deref(), Some("246 tests passés"));

    // Without a plan, the squares are the points: the closed ones first.
    let mut one = One::running();
    let mut open = TaskPoint::new(1, ago(60), "Le bouton\n\nIl ne fait rien du tout.", false);
    open.number = 1;
    open.item.title = "Le bouton".into();
    let mut good = TaskPoint::new(2, ago(60), "Le tri", false);
    good.number = 2;
    good.item.title = "Le tri".into();
    good.item.status = ItemStatus::Dropped;
    good.item.log.push(ItemEntry {
        at: noon(),
        by: Actor::Human,
        status: None,
        text: Some("Déjà fait ailleurs.".into()),
    });
    one.task.points = ([open, good].iter())
        .map(|point| PointView::new(point, |_| false))
        .collect();
    one.glance().points.todo = 1;
    one.glance().points.closed = 1;
    let [fr, _] = shown(&one);
    assert!(fr[0].tip[0].starts_with("Point 2, "), "{:?}", fr[0].tip);
    let said = fr[0].detail.result.as_deref();
    assert_eq!(said, Some("Déjà fait ailleurs."));
    assert_eq!(fr[1].tip[1], "Le bouton");
    let asked = fr[1].detail.asked.as_deref();
    assert_eq!(asked, Some("Le bouton Il ne fait rien du tout."));
}

#[test]
fn a_point_to_check_is_neither_done_nor_to_do() {
    let mut one = One::running();
    let points = &mut one.glance().points;
    (points.todo, points.to_check, points.closed) = (1, 2, 1);
    use StepState::{Done, ToCheck, Todo};
    assert_eq!(states(&one), [Done, ToCheck, ToCheck, Todo]);
    assert_eq!(shown(&one)[0][1].tip, ["Point 2 sur 4, à vérifier"]);
}

#[test]
fn a_task_that_is_over_has_full_squares() {
    use StepState::{Done, Failed, ToCheck, Todo};
    for over in [Group::Finished, Group::Closed] {
        assert_eq!(ToCheck.drawn_in(over), Done);
        assert_eq!(Todo.drawn_in(over), Todo);
        assert_eq!(Failed.drawn_in(over), Failed);
    }
    assert_eq!(ToCheck.drawn_in(Group::YourTurn), ToCheck);
}
