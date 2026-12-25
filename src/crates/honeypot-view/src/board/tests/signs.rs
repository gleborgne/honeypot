//! The sign of a card says the state the sentence says, and nothing more when nobody knows.

use honeypot_client::{CirclesCause, StallDetails, StallRule};
use honeypot_core::ExecutionStatus;
use honeypot_core::projection::Activity;

use super::sample::*;
use super::*;
use crate::style::AppIcon;

fn of(one: &One, silent: bool, cut: bool) -> Sign {
    one.on(|row, scene| {
        let say = sentence(row, scene);
        sign(row, &say, scene.alert(&row.task), silent, cut)
    })
}

fn circles_too() -> One {
    One::running()
        .asks(stuck(StallRule::NoProgress, StallDetails::default()))
        .asks(circles(CirclesCause::SameCheck, 4, "lit un ticket"))
}

#[test]
fn the_error_it_repeats_goes_away_with_the_circles() {
    let repeated = stuck(StallRule::RepeatedError, StallDetails::default());
    let one = circles_too().asks(repeated);
    one.on(|row, scene| {
        let first = scene.alert(&row.task).unwrap();
        let ids = |alert| -> Vec<String> {
            let ids = scene.same_trouble(alert);
            ids.iter().map(ToString::to_string).collect()
        };
        // The silence of an agent is another trouble: it stays.
        assert_eq!(ids(first), ["ask-1", "ask-2"]);
        assert_eq!(ids(&one.inbox[0]), ["ask-0"]);
        assert_eq!(ids(&one.inbox[2]), ["ask-2"]);
    });
}

#[test]
fn circles_come_before_any_other_alert() {
    assert_eq!(of(&circles_too(), false, false), Sign::Circles);
    let silent = One::running().asks(stuck(StallRule::NoProgress, StallDetails::default()));
    assert_eq!(of(&silent, false, false), Sign::Stuck);
}

#[test]
fn a_cut_hides_what_moves_and_keeps_what_is_over_or_yours() {
    let yours = One::running()
        .idle(ExecutionStatus::Running)
        .asks(question("Which one?"));
    let done = One::running().idle(ExecutionStatus::Succeeded);
    for cut in [false, true] {
        assert_eq!(of(&yours, false, cut), Sign::Yours);
        assert_eq!(of(&done, false, cut), Sign::Done);
    }
    assert_eq!(of(&One::running(), false, false), Sign::Working);
    assert_eq!(of(&One::running(), false, true), Sign::Offline);
    assert_eq!(of(&circles_too(), false, true), Sign::Offline);
}

#[test]
fn a_machine_that_does_not_answer_has_an_empty_sign() {
    assert_eq!(of(&circles_too(), true, false), Sign::Silent);
}

#[test]
fn what_is_absent_has_no_icon() {
    let mut one = One::running();
    one.glance().files = Some(files(0, true));
    assert_eq!(chip_icon(ChipKind::Files, &one.task), None);
    one.glance().files = Some(files(3, true));
    assert_eq!(
        chip_icon(ChipKind::Files, &one.task),
        Some(AppIcon::FileWrite)
    );
    one.glance().action = Some(action("Read", Activity::Exploring, "src/a.rs", 2));
    assert_eq!(
        chip_icon(ChipKind::Action, &one.task),
        Some(AppIcon::Reading)
    );
}
