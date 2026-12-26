//! What can be done with a point, what is said once it is done, "Do again".

use honeypot_client::board::BoardTask;
use honeypot_core::ExecutionStatus;

use super::sample::*;
use crate::points::*;
use PointGesture as G;

fn kinds(task: &BoardTask, ix: usize) -> (Vec<G>, Vec<G>) {
    let of = gestures(task, &task.points[ix]);
    let kinds = |list: Vec<Gesture>| list.into_iter().map(|g| g.kind).collect();
    (kinds(of.main), kinds(of.menu))
}

#[test]
fn each_state_offers_what_the_service_accepts() {
    let task = every_state();
    let all: Vec<_> = (0..9).map(|ix| kinds(&task, ix)).collect();
    assert_eq!(all[0], (vec![G::Good, G::Redo], vec![G::Drop]));
    assert_eq!(all[1], (vec![G::Complete], vec![G::Down, G::Drop]));
    // The agent stopped: there is no remark to add to.
    assert_eq!(all[2], (vec![], vec![G::Up, G::Drop]));
    assert_eq!(
        all[3],
        (vec![G::TakeBack, G::Edit], vec![G::Drop, G::Delete])
    );
    assert_eq!(all[4], (vec![], vec![G::Drop]));
    assert_eq!(
        all[5],
        (
            vec![G::Edit, G::CancelPromise],
            vec![G::Down, G::Drop, G::Delete]
        )
    );
    assert_eq!(all[7], (vec![G::Redo], vec![]));
    assert_eq!(all[8], (vec![G::Restore], vec![]));
}

#[test]
fn a_point_an_agent_read_once_is_neither_changed_nor_deleted() {
    let mut back = point(1, "Un");
    back.rounds = vec![judged(answered(30, 20, None), 10, false, None)];
    let task = task(vec![back]);
    let of = gestures(&task, &task.points[0]);
    assert!(!of.offers(G::Edit) && !of.offers(G::Delete) && of.offers(G::Drop));
}

#[test]
fn a_closed_task_only_says_what_the_work_is_worth() {
    let mut task = every_state();
    task.closed_at = Some(noon());
    let all: Vec<_> = (0..9).map(|ix| kinds(&task, ix)).collect();
    assert_eq!(all[0], (vec![G::Good, G::Redo], vec![]));
    assert_eq!(all[8].0, [G::Restore]);
    assert!((1..7).all(|ix| all[ix] == (vec![], vec![])));
}

#[test]
fn dropping_a_point_in_progress_says_the_agent_is_told() {
    let task = every_state();
    let hint = both(|| {
        gestures(&task, &task.points[4]).menu[0]
            .hint
            .clone()
            .unwrap()
    });
    assert_eq!(
        hint,
        [
            "Dev est prévenu : ce point n'est plus à faire.",
            "Dev is told: this point is no longer to do."
        ]
    );
}

#[test]
fn a_move_names_every_point_and_stays_in_its_group() {
    let task = every_state();
    assert_eq!(
        moved(&task, 12, false),
        Some(vec![11, 13, 12, 14, 15, 16, 17, 18, 19])
    );
    assert_eq!(moved(&task, 12, true), None);
    assert_eq!(moved(&task, 99, true), None);
    // Its neighbour may be further in the list.
    let mut apart = every_state();
    apart.points.swap(6, 8);
    assert_eq!(
        moved(&apart, 16, false),
        Some(vec![11, 12, 13, 14, 15, 19, 18, 17, 16])
    );
}

#[test]
fn a_gesture_says_what_it_did_and_how_it_is_undone() {
    let task = every_state();
    let say = |kind, ix: usize| both(|| done(kind, &task.points[ix]));
    let [fr, en] = say(G::Good, 0);
    assert_eq!(
        [&*fr.text, &*en.text],
        ["Point 11 vérifié", "Point 11 reviewed"]
    );
    let undo = fr.undo.unwrap();
    assert_eq!((&*undo.label, undo.call), ("Annuler", Undoing::Restore(11)));
    assert_eq!(undo.undone, "Le point 11 est de nouveau à vérifier");
    // An opinion replaces one: the first comes back, with its remark.
    let undo = say(G::Complete, 1)[0].undo.clone().unwrap();
    let Undoing::Judge(12, before) = undo.call else {
        panic!("{:?}", undo.call)
    };
    assert_eq!(before.note.as_deref(), Some("Encore floues sur la carte."));
    assert_eq!(undo.undone, "Ta remarque d'avant est rétablie");
    assert_eq!(say(G::Up, 5)[0].text, "");
    assert_eq!(say(G::TakeBack, 3)[0].undo, None);
    let undo = say(G::CancelPromise, 5)[1].undo.clone().unwrap();
    assert_eq!(
        undo.call,
        Undoing::Promise(vec![(vec![16], Some(honeypot_core::PointPromise::Review))])
    );
    // No call gives a private point back: it is held.
    let [fr, _] = both(|| done_private(G::Delete, None));
    assert_eq!(fr.undo.unwrap().call, Undoing::NotSentYet);
    let [fr, _] = both(|| done_private(G::Share, Some(&task.points[6])));
    assert_eq!(fr.text, "Point partagé : c'est le point 17");
}

#[test]
fn doing_again_says_no_agent_starts() {
    let task = every_state();
    let form = |ix: usize, place| both(|| redo_form(&task.points[ix], place));
    let [fr, en] = form(0, RedoIn::List);
    assert_eq!(
        (&*fr.title, &*fr.text, &*fr.save),
        ("À refaire", "", "Noter")
    );
    assert_eq!(
        fr.foot,
        "Le point revient dans « À reprendre ». Aucun agent ne démarre."
    );
    assert_eq!(
        en.foot,
        "The point goes back to “To resume”. No agent starts."
    );
    // The remark already given is there to be completed.
    let [fr, _] = form(1, RedoIn::List);
    assert_eq!(fr.title, "Compléter la remarque");
    assert_eq!(fr.text, "Encore floues sur la carte.");
    let [fr, _] = form(0, RedoIn::Review { narrow: false });
    assert_eq!(fr.foot, "Part avec « Demander des corrections ».");
    // A good point done again starts from nothing.
    assert_eq!(form(7, RedoIn::List)[0].title, "À refaire");
    assert_eq!(redo("  ", None).note, None);
    assert_eq!(
        redo(" Flou ", Some("v2".into())).note.as_deref(),
        Some("Flou")
    );
    assert!(good(None).good);
}

#[test]
fn points_become_a_task_unless_they_are_closed() {
    let task = every_state();
    let form = both(|| to_task_form(&task, &[17, 12, 18, 99]).unwrap());
    assert_eq!(form[0].ids, [12, 17]);
    assert_eq!(form[0].title, "Nouvelle tâche avec 2 points");
    assert_eq!(form[1].title, "New task with 2 points");
    assert_eq!(form[0].placeholder, "Les images sont floues");
    assert_eq!(to_task_form(&task, &[18, 19]), None);
    assert_eq!(
        (task_title("  "), task_title(" A ")),
        (None, Some("A".into()))
    );
    assert_eq!(
        both(|| moved_to_task(1))[0],
        (
            "Nouvelle tâche créée avec 1 point".to_owned(),
            "Ouvrir la tâche".to_owned()
        )
    );
}

#[test]
fn a_point_has_one_name_for_its_state() {
    let task = every_state();
    let words = both(|| {
        let words = task.points.iter().map(|p| state_word(p.state));
        words.collect::<Vec<_>>().join(", ")
    });
    assert_eq!(
        words[0],
        "À vérifier, À reprendre, À reprendre, Envoyé, En cours, Disponible, Disponible, \
         Vérifié, Écarté"
    );
    assert!(words[1].starts_with("To review, To resume"));
    let mut task = task;
    assert!(!review(&task));
    task.status = Some(ExecutionStatus::WaitingReview);
    assert!(review(&task));
}

#[test]
fn a_reason_to_drop_is_short_and_not_required() {
    let task = every_state();
    let form = both(|| drop_form(&task, &task.points[4]));
    assert_eq!(form[0].title, "Écarter le point 15");
    assert_eq!(form[1].title, "Drop point 15");
    assert_eq!(form[0].placeholder, "Pourquoi ? (facultatif)");
    // It is in progress: the agent is told.
    assert_eq!(form[1].foot, "Dev is told: this point is no longer to do.");
    let quiet = both(|| drop_form(&task, &task.points[6]));
    assert_eq!(quiet[1].foot, "The point stays under “Handled”.");
    assert_eq!(reason("  "), None);
    assert_eq!(reason(" Plus utile\n").as_deref(), Some("Plus utile"));
}
