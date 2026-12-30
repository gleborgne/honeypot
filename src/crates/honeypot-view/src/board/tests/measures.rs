//! The count and the bar: singular, plural, added steps, several plans, none, finished.

use honeypot_client::{DecisionBody, VerdictKind};
use honeypot_core::ExecutionStatus;
use honeypot_core::projection::{PlanCount, PlanKind, TaskGlance};

use super::sample::*;
use super::*;

fn with(plans: Vec<PlanCount>) -> One {
    let mut one = One::running();
    one.glance().plans = plans;
    one
}

fn of(one: &One) -> Measure {
    one.on(|row, _| measure(row)).expect("a measure")
}

fn lines(one: &One) -> [String; 2] {
    one.both(|row, _| measure(row).expect("a measure").line())
}

#[test]
fn one_step_done_is_singular_and_none_too_in_french() {
    let line = |done, total| lines(&with(vec![plan(PlanKind::Plan, done, total)]));
    assert_eq!(line(0, 6), ["0 fait sur 6", "0 of 6 done"]);
    assert_eq!(line(1, 6), ["1 fait sur 6", "1 of 6 done"]);
    assert_eq!(line(2, 6), ["2 faits sur 6", "2 of 6 done"]);
    assert_eq!(line(1, 1), ["1 fait sur 1", "1 of 1 done"]);
}

#[test]
fn the_bar_has_one_part_for_each_step() {
    use Segment::{Added, Doing, Done, Todo};
    let mut grown = plan(PlanKind::Plan, 2, 6);
    grown.added = 2;
    let measure = of(&with(vec![grown.clone()]));
    assert_eq!(measure.segments, [Done, Done, Doing, Todo, Added, Added]);
    assert_eq!(
        measure.words,
        of(&with(vec![plan(PlanKind::Plan, 2, 6)])).words
    );
    assert_eq!(
        lines(&with(vec![grown.clone()])),
        ["2 faits sur 6, +2 étapes", "2 of 6 done, +2 steps"]
    );
    grown.added = 1;
    assert_eq!(
        lines(&with(vec![grown.clone()])),
        ["2 faits sur 6, +1 étape", "2 of 6 done, +1 step"]
    );
    // An added step that is done is not dotted any more, and a wrong count draws no more parts.
    (grown.done, grown.doing, grown.added) = (6, 1, 9);
    assert_eq!(of(&with(vec![grown])).segments, [Done; 6]);
}

#[test]
fn a_long_plan_joins_the_steps_that_look_the_same() {
    use Segment::{Doing, Done, Todo};
    let short = of(&with(vec![plan(PlanKind::Plan, 2, 24)]));
    assert_eq!(short.pieces().len(), 24);
    let long = of(&with(vec![plan(PlanKind::Plan, 2, 25)]));
    assert_eq!(long.pieces(), [(Done, 2), (Doing, 1), (Todo, 22)]);
}

#[test]
fn several_plans_are_named_and_never_added_up() {
    let mut service = plan(PlanKind::Agent, 2, 6);
    service.owner_label = Some("Service".into());
    let mut screen = plan(PlanKind::Agent, 1, 5);
    screen.owner = Some("ecran-2".into());
    let audit = plan(PlanKind::Audit, 4, 9);
    let one = with(vec![service.clone(), screen, audit.clone()]);
    let told = one.both(|row, _| {
        let measure = measure(row).unwrap();
        assert_eq!(measure.segments.len(), 6);
        (measure.words, measure.others)
    });
    assert_eq!(told[0].0, "Service : 2 faits sur 6");
    assert_eq!(told[1].0, "Service: 2 of 6 done");
    assert!(told[0].1[0].ends_with(" : 1 fait sur 5"), "{:?}", told[0].1);
    assert_eq!(told[0].1[1], "Audit : 4 traités sur 9");
    assert_eq!(told[1].1[1], "Audit: 4 of 9 handled");
    // Alone, a plan needs no name; an audit always says it is one.
    assert_eq!(
        lines(&with(vec![service])),
        ["2 faits sur 6", "2 of 6 done"]
    );
    let shorts = with(vec![audit]).both(|row, _| measure(row).unwrap().short);
    assert_eq!(shorts, ["Audit : 4 sur 9", "Audit: 4 of 9"]);
}

#[test]
fn without_a_plan_the_points_are_counted() {
    let mut one = One::running();
    let points = &mut one.glance().points;
    (points.todo, points.doing, points.to_check, points.closed) = (1, 1, 1, 2);
    assert_eq!(
        lines(&one),
        [
            "1 point à vérifier, 1 en cours, 1 à faire",
            "1 point to review, 1 in progress, 1 to do"
        ]
    );
    let points = &mut one.glance().points;
    // An agent says one is done: it still waits for the human.
    (points.to_check, points.closed) = (1, 0);
    assert_eq!(
        lines(&one),
        [
            "1 point à vérifier, 1 en cours, 1 à faire",
            "1 point to review, 1 in progress, 1 to do"
        ]
    );
    one.glance().points.to_check = 0;
    assert_eq!(
        lines(&one),
        ["0 point traité sur 2", "0 of 2 points handled"]
    );
}

#[test]
fn without_plan_nor_point_there_is_no_bar() {
    let one = with(vec![plan(PlanKind::Agent, 0, 0)]);
    assert_eq!(one.on(|row, _| measure(row)), None);
    let chips = one.both(|row, scene| {
        let chips = chips(row, scene, SayKind::State);
        chips.into_iter().map(|c| c.text).collect::<Vec<_>>()
    });
    assert_eq!(chips, [["Aucun plan annoncé"], ["No plan announced"]]);
}

#[test]
fn files_show_the_work_goes_on_without_a_plan() {
    let kinds = |count| {
        let mut one = with(vec![]);
        one.glance().files = Some(files(count, true));
        one.on(|row, scene| {
            let chips = chips(row, scene, SayKind::State);
            chips.into_iter().map(|c| c.kind).collect::<Vec<_>>()
        })
    };
    assert_eq!(kinds(0), [ChipKind::NoPlan, ChipKind::Files]);
    assert_eq!(kinds(4), [ChipKind::Files]);
}

#[test]
fn an_older_service_still_gives_its_steps() {
    let mut one = One::running();
    one.task.glance = TaskGlance::default();
    one.task.progress = Some(TaskProgress {
        done: 1,
        total: 3,
        current: Some("tests".into()),
        steps: Vec::new(),
    });
    let measure = of(&one);
    assert_eq!(
        measure.segments,
        [Segment::Done, Segment::Doing, Segment::Todo]
    );
}

#[test]
fn the_colour_says_who_must_move() {
    let one = with(vec![plan(PlanKind::Plan, 2, 6)]);
    assert_eq!(of(&one).mood, Mood::Plain);
    let asked = one.asks(question("Oui ?"));
    assert_eq!(of(&asked).mood, Mood::Plain);
    let mut held = asked;
    held.glance().agents.clear();
    held.task.agents = 0;
    assert_eq!(of(&held).mood, Mood::Yours);

    let over = with(vec![plan(PlanKind::Plan, 6, 6)]).idle(ExecutionStatus::Succeeded);
    let measure = of(&over);
    assert_eq!(measure.mood, Mood::Good);
    assert_eq!(measure.segments, [Segment::Done; 6]);
    let given_up = with(vec![plan(PlanKind::Plan, 2, 6)]).idle(ExecutionStatus::Cancelled);
    assert_eq!(of(&given_up).mood, Mood::Plain);
}

#[test]
fn the_fixes_asked_for_are_work_left() {
    use super::sentences::verdict_of_the_demo;
    let asked = |kind| {
        let mut verdict = verdict_of_the_demo();
        verdict.kind = kind;
        verdict.points = vec!["One".into(), "Two".into()];
        let body = DecisionBody::DiffReview {
            summary: String::new(),
            verdict: Some(verdict),
            files: 0,
            last_step: false,
            unchanged: false,
        };
        let mut one = One::running()
            .idle(ExecutionStatus::WaitingReview)
            .asks(body);
        one.glance().plans = vec![plan(PlanKind::Plan, 5, 5)];
        one
    };
    let one = asked(VerdictKind::ChangesRequested);
    assert_eq!(
        lines(&one),
        ["5 faits sur 5, +2 corrections", "5 of 5 done, +2 fixes"]
    );
    assert_eq!(of(&one).segments[5..], [Segment::Added; 2]);
    assert_eq!(
        lines(&asked(VerdictKind::Approved)),
        ["5 faits sur 5", "5 of 5 done"]
    );
}

#[test]
fn a_card_says_in_one_word_what_it_asks() {
    let word = |one: &One| one.both(|row, _| kind_word(row));
    let failure = DecisionBody::StepFailure {
        agent: None,
        error: "exit 1".into(),
    };
    let told = |fr: &str, en: &str| [Some(fr.to_owned()), Some(en.to_owned())];
    assert_eq!(
        word(&One::running().asks(failure)),
        told("Échec", "Failure")
    );
    assert_eq!(
        word(&One::running().idle(ExecutionStatus::Interrupted)),
        told("Arrêt", "Stopped")
    );
    // It works: nothing is asked.
    assert_eq!(word(&One::running()), [None, None]);
}
