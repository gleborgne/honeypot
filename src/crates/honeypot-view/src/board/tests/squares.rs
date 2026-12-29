//! The squares of the steps, and the colour of the head of a task.

use honeypot_client::board::Doing as DoingNow;
use honeypot_core::projection::{PlanKind, WaitReason};
use honeypot_core::{ExecutionStatus, PlanStatus, PlanStep};

use super::sample::*;
use super::*;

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
