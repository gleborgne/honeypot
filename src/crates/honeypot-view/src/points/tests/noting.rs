//! A new point, from anywhere.

use honeypot_core::{ExecutionStatus, PointPlace, PrivatePoint};

use super::sample::*;
use crate::points::*;

#[test]
fn the_form_opens_with_the_place_already_in_words() {
    let task = task(Vec::new());
    let draft = PointDraft::at(code(48, 48), For::Task);
    let [fr, en] = both(|| note_form(&draft, Some(&task)));
    assert_eq!([&*fr.title, &*en.title], ["Nouveau point", "New point"]);
    assert_eq!(fr.task.as_deref(), Some("dans Menu sur mobile"));
    assert_eq!(fr.place.unwrap().text, "menu.tsx, ligne 48");
    let choices = fr.choices.map(|(_, words)| words);
    assert_eq!(choices, ["Partager avec la tâche", "Garder pour moi"]);
    assert_eq!(
        fr.foot,
        "Le point devient disponible. Aucun agent ne démarre."
    );
    let key = match cfg!(target_os = "macos") {
        true => "Cmd+Entrée",
        false => "Ctrl+Entrée",
    };
    assert_eq!((&*fr.save, &*fr.save_key), ("Noter", key));
    let mine = PointDraft {
        keep: For::Me,
        ..draft
    };
    let foot = both(|| note_form(&mine, None).foot);
    assert_eq!(foot, ["Aucun agent ne le voit.", "No agent sees it."]);
    // No task chosen: no name, no place in words.
    let form = note_form(&mine, None);
    assert_eq!((form.task, form.place), (None, None));
}

#[test]
fn a_draft_is_sent_once_it_has_words_and_a_task() {
    let mut task = task(Vec::new());
    let mut draft = PointDraft::at(code(48, 48), For::Task);
    let refused = both(|| draft.ready(None).unwrap_err());
    assert_eq!(refused[0], "Choisis d'abord une tâche");
    draft.text = " \n".into();
    assert!(draft.ready(Some(&task)).is_err());
    draft.text = " Trop grand \n".into();
    task.status = Some(ExecutionStatus::WaitingReview);
    let Ok(Noting::Shared(point)) = draft.ready(Some(&task)) else {
        panic!("a point of the task")
    };
    assert_eq!((&*point.text, point.review), ("Trop grand", true));
    assert_eq!(point.place, Some(code(48, 48)));
    draft.keep = For::Me;
    assert!(matches!(
        draft.ready(Some(&task)),
        Ok(Noting::Private { place: Some(_), .. })
    ));
}

#[test]
fn a_place_nothing_can_be_made_of_is_left_out() {
    let place = PointPlace::Code {
        repo: None,
        path: String::new(),
        revision: None,
        side: honeypot_core::NoteSide::New,
        lines: honeypot_core::PlaceLines { start: 0, end: 0 },
        excerpt: String::new(),
    };
    assert_eq!(place.clone().bounded(), None);
    assert_eq!(PointDraft::at(place, For::Task).place, None);
}

#[test]
fn a_picture_alone_is_a_point() {
    let task = task(Vec::new());
    let mut draft = PointDraft::with_picture("capture.png", For::Task);
    assert!(draft.ready(Some(&task)).is_ok());
    let [fr, _] = both(|| note_form(&draft, Some(&task)));
    assert_eq!(fr.pictures[0].label, "image 1");
    assert_eq!(fr.picture.photo, "Autre photo");
    draft.text.insert_str(0, "Vois ici\n");
    draft.remove_picture("capture.png");
    assert_eq!(draft.text.trim(), "Vois ici");
    assert_eq!(note_form(&draft, None).pictures, []);
}

#[test]
fn a_noted_point_can_be_taken_away() {
    let task = every_state();
    let [fr, en] = both(|| noted(&task.points[6]));
    assert_eq!(fr.text, "Point 17 noté. Aucun agent ne démarre.");
    assert_eq!(en.text, "Point 17 saved. No agent starts.");
    let undo = fr.undo.unwrap();
    assert_eq!(undo.call, Undoing::Delete(17));
    assert_eq!(undo.undone, "Le point 17 est retiré");
    let mine = PrivatePoint {
        id: "p-1".into(),
        at: noon(),
        text: "Demander".into(),
        place: None,
    };
    let [fr, _] = both(|| noted_private(&mine));
    assert_eq!(fr.text, "Point gardé pour toi");
    assert_eq!(fr.undo.unwrap().call, Undoing::DeletePrivate("p-1".into()));
}

#[test]
fn an_edit_starts_from_the_text_and_needs_a_change() {
    let task = every_state();
    let [fr, en] = both(|| edit_form(&task.points[5]));
    assert_eq!((&*fr.title, &*en.title), ("Point 16", "Point 16"));
    assert_eq!(fr.text, task.points[5].text);
    assert_eq!(edited("Un", " Un "), None);
    assert_eq!(edited("Un", "  "), None);
    assert_eq!(edited("Un", " Deux ").unwrap().text, "Deux");
}
