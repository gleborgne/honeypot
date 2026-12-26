//! What only the phone page shows.

use honeypot_client::{CirclesCause, DecisionBody};
use honeypot_core::ExecutionStatus;
use honeypot_core::projection::{Activity, WaitReason};

use super::sample::*;
use super::*;
use crate::board::phone;

#[test]
fn the_title_counts_what_waits_for_the_human() {
    let one = One::running()
        .idle(ExecutionStatus::WaitingAnswer)
        .asks(question("Garder ?"));
    let title = |one: &One| one.both(|_, scene| phone::title(&scene.board(None)));
    assert_eq!(title(&one), ["1 t'attend", "1 waits for you"]);
    let calm = One::running();
    assert_eq!(
        title(&calm),
        calm.both(|_, scene| scene.board(None).title())
    );
}

#[test]
fn only_what_was_finished_yesterday_says_its_hour() {
    let hour = |minutes: i64| {
        let mut one = One::running().idle(ExecutionStatus::Succeeded);
        one.task.updated_at = ago(minutes);
        one.on(phone::finished_yesterday)
    };
    let noon = crate::viewmodel::local_clock(noon());
    assert_eq!(hour(24 * 60), Some(noon));
    assert_eq!(hour(60), None, "today");
    assert_eq!(hour(3 * 24 * 60), None, "before");
    assert_eq!(One::running().on(phone::finished_yesterday), None);
}

#[test]
fn where_it_stands_does_not_repeat_the_cards_above_it() {
    let mut one = One::running()
        .idle(ExecutionStatus::WaitingAnswer)
        .asks(question("Garder ?"));
    one.glance().tests = Some(passed(212, 90));
    one.glance().tests.as_mut().unwrap().changes_since = 3;
    let stands = |one: &One| {
        one.both(|row, scene| {
            let stands = phone::stands(row, scene);
            (stands.say.map(|say| say.text), stands.tests)
        })
    };
    let [fr, en] = stands(&one);
    assert_eq!(fr.0, None);
    assert_eq!(fr.1.unwrap(), "212 tests réussis, 3 modifications depuis");
    assert_eq!(en.1.unwrap(), "212 tests passed, 3 changes since");

    one.glance().said = Some(said("Le menu répond.", 96));
    assert_eq!(stands(&one)[0].0.as_deref(), Some("« Le menu répond. »"));
    let when = one.both(|row, scene| phone::stands(row, scene).when.unwrap());
    assert_eq!(when, ["à 10 h 24", "at 10:24"]);
}

#[test]
fn a_result_is_said_once() {
    let mut one = One::running();
    one.glance().tests = Some(passed(212, 2));
    let stands = one.on(phone::stands);
    assert_eq!(stands.say.unwrap().kind, SayKind::Result);
    assert_eq!(stands.tests, None);
}

#[test]
fn the_agents_at_work_say_what_they_do_and_for_how_long() {
    let mut one = One::running().asks(circles(CirclesCause::SameCheck, 4, ""));
    if let DecisionBody::StuckAlert { agent, .. } = &mut one.inbox[0].body {
        *agent = Some("dev".to_owned());
    }
    let glance = one.glance();
    glance.agents[0].action = Some(action("Bash", Activity::Editing, "src/menu.tsx", 2));
    glance
        .agents
        .insert(0, waits("boss", "Chef", WaitReason::Children));
    glance.agents[0].wait_for = vec!["dev".to_owned()];
    glance.agents.push(agent("lot-2", "Lot 2"));
    let [fr, en] = one.both(phone::agents_at_work);
    let lines = |rows: &[phone::AgentRow]| -> Vec<String> {
        let line = |r: &phone::AgentRow| format!("{}: {}", r.name, r.does);
        rows.iter().map(line).collect()
    };
    assert_eq!(
        lines(&fr),
        [
            "Dev: Modifie menu.tsx, 2 min",
            "Lot 2: Travaille, 5 min",
            "Chef: Attend Dev, 5 min"
        ]
    );
    assert_eq!(lines(&en)[0], "Dev: Changes menu.tsx, 2 min");
    assert_eq!(
        fr.iter()
            .map(|r| (r.working, r.circles))
            .collect::<Vec<_>>(),
        [(true, true), (true, false), (false, false)]
    );
    assert!(one.on(|row, scene| phone::circles_alert(row, scene).is_some()));

    // Nobody works: there is no such card.
    let mut asleep = One::running();
    asleep.glance().agents = vec![waits("boss", "Chef", WaitReason::Children)];
    assert!(asleep.on(phone::agents_at_work).is_empty());
}
