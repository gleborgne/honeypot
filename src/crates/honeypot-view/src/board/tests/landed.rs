//! A work already in the main branch, or taken up again once the task was over: only the human says
//! that the task is over.

use honeypot_client::{VerdictKind, VerdictView};

use super::super::{
    phone::stands,
    scene::{at_words, over_at},
};
use super::sample::*;
use super::*;
use crate::group_actions::{Batch, GroupAction};
use crate::row_actions::{RowAction, row_actions};

fn review(verdict: Option<VerdictView>) -> DecisionBody {
    DecisionBody::DiffReview {
        summary: "Le menu marche au clavier".into(),
        files: 3,
        last_step: true,
        unchanged: false,
        verdict,
    }
}

fn merged() -> One {
    let mut one = One::running().idle(ExecutionStatus::WaitingReview);
    one.glance().landed = Some("main".into());
    one
}

#[test]
fn a_merged_work_waits_for_the_human_to_close_it() {
    let one = merged().asks(review(None));
    assert_eq!(
        one.says(),
        [
            "Déjà dans main : à toi de dire si c'est fini.",
            "Already in main: you say if it is over."
        ]
    );
    let head = one.both(|row, scene| task_head(row, scene).title);
    assert_eq!(
        head,
        [
            "Déjà dans main : à toi de dire si c'est fini",
            "Already in main: you say if it is over"
        ]
    );
    one.on(|row, _| {
        assert_eq!((row.group, row.is_over()), (Group::YourTurn, false));
        // Its review can still be answered: that is how the human ends it.
        assert!(row.decision.is_some() && row.task.closed_at.is_none());
        assert_eq!(head_tone(row), HeadTone::Yours);
    });
}

#[test]
fn a_pinned_task_that_only_waits_to_be_closed_stays_among_the_pinned_ones() {
    let mut resumed = One::running().idle(ExecutionStatus::Succeeded);
    resumed.glance().resumed_at = Some(ago(10));
    for mut one in [merged().asks(review(None)), resumed] {
        let id = one.task.id.clone();
        let place = |one: &One| one.on(|_, scene| scene.board(None).place_of(&id));
        let open = |one: &One| one.on(|_, scene| scene.board(None).open());
        let before = open(&one);
        assert_eq!(place(&one), Some(Group::YourTurn));
        one.task.pinned_at = Some(ago(1));
        assert_eq!(place(&one), Some(Group::Pinned));
        assert_eq!(open(&one), before);
        let board = one.on(|_, scene| scene.board(None).without_pins());
        assert_eq!(board.place_of(&id), Some(Group::YourTurn));
    }
}

#[test]
fn a_task_taken_up_again_waits_for_the_human_to_say_it_is_over() {
    let mut one = One::running().idle(ExecutionStatus::Succeeded);
    one.on(|row, _| assert_eq!(row.group, Group::Finished));
    one.glance().resumed_at = Some(ago(10));
    one.on(|row, _| {
        assert_eq!((row.group, row.is_over()), (Group::YourTurn, false));
        assert_eq!(head_tone(row), HeadTone::Yours);
        let actions = crate::row_actions::actions_of_row(row);
        assert!(actions.contains(&crate::row_actions::RowAction::Close));
        assert!(actions.contains(&crate::row_actions::RowAction::Delete));
    });
    assert_eq!(
        one.says(),
        [
            "Travail repris puis terminé : à toi de dire si c'est fini.",
            "Resumed, then done: you say if it is over."
        ]
    );
    one.task.closed_at = Some(ago(1));
    one.on(|row, _| assert_eq!(row.group, Group::Closed));
}

#[test]
fn merged_work_uses_the_last_agent_end_even_after_a_rename() {
    let mut one = merged().asks(review(None));
    one.task.ended_at = None;
    one.glance().last_agent_end = Some(ago(10));
    let mut old = plan(honeypot_core::projection::PlanKind::Plan, 0, 6);
    old.doing = 0;
    one.glance().plans.push(old);
    for edit in [180, 1] {
        one.task.updated_at = ago(edit);
        one.on(|row, scene| {
            assert!(row.landed);
            let when = at_words(ago(10), scene.now);
            assert_eq!(stands(row, scene).when, Some(when));
            assert!(measure(row).is_none());
            assert_eq!(over_at(&row.task), ago(10));
        });
    }
}

#[test]
fn a_merged_task_can_be_deleted_at_once() {
    let one = merged().asks(review(None));
    one.on(|row, _| {
        assert_eq!(
            row_actions(&row.task),
            [RowAction::Close, RowAction::Delete]
        );
        let rows = std::slice::from_ref(row);
        let all = Batch::new(GroupAction::Delete, rows).expect("Delete all takes it");
        assert_eq!(all.tasks.len(), 1);
        // Its review waits: closing it is asked for one by one.
        assert!(Batch::new(GroupAction::Close, rows).is_none());
    });
    let mut works = One::running();
    works.glance().landed = Some("main".into());
    works.on(|row, _| assert_eq!(row_actions(&row.task)[0], RowAction::Pause));
}

fn noted() -> One {
    let mut one = merged();
    one.task.recap = Some(honeypot_core::projection::Recap {
        noted_at: None,
        batch: "run-1".into(),
        ended_at: ago(5),
        note: honeypot_core::batch::BatchNote {
            focus: None,
            done: vec![
                "Hidden summaries went from 80 reads to zero in simulation.".into(),
                "Polling stopped.".into(),
            ],
            left: vec!["Measure battery use on a phone.".into()],
            decide: vec!["Which phone?".into()],
            now: None,
        },
    });
    one
}

#[test]
fn merged_card_leads_with_the_outcome_and_the_preview_adds_only_new_information() {
    let one = noted().asks(review(None));
    let say = one.say();
    assert!(say.short.contains("80 reads"));
    assert!(one.says()[1].ends_with("Already in main: you say if it is over."));
    let peek = one.on(preview);
    let lines: Vec<_> = peek.recap.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(
        lines,
        [
            "Polling stopped.",
            "Which phone?",
            "Measure battery use on a phone."
        ]
    );
    assert!(peek.request.is_some());
}

#[test]
fn a_new_turn_or_a_real_question_takes_priority_over_the_logbook() {
    let one = noted().asks(question("Which account?"));
    assert_eq!(one.say().kind, SayKind::Decision);
    let mut one = noted();
    one.glance().last_agent_end = Some(ago(1));
    assert!(!one.say().text.contains("80 reads"));
    assert_eq!(one.on(preview).recap.len(), 2);
}

#[test]
fn what_else_waits_still_comes_first() {
    let asks = merged()
        .asks(review(None))
        .asks(question("Quelle couleur ?"));
    asks.on(|row, _| {
        assert_eq!((row.group, row.landed), (Group::YourTurn, false));
        assert_eq!(row.to_decide(), 1);
    });
    let refused = VerdictView {
        kind: VerdictKind::ChangesRequested,
        agent: "rev".into(),
        points: vec!["Trop lent".into()],
        criteria: Vec::new(),
    };
    let refused = merged().asks(review(Some(refused)));
    refused.on(|row, _| assert_eq!(row.group, Group::YourTurn));
    // An agent works again.
    let mut works = One::running();
    works.glance().landed = Some("main".into());
    works.on(|row, _| assert_eq!(row.group, Group::Moving));
}
