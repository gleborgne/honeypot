use super::*;
use crate::points::PointGesture;
use crate::style::BtnKind;

fn open(shown: &Shown) -> [OpenRequest; 2] {
    shown.both(|review| open_request(review).unwrap())
}

fn labels(gestures: &[RequestGesture]) -> Vec<&str> {
    gestures.iter().map(|g| g.label.as_str()).collect()
}

#[test]
fn a_request_shows_what_was_asked_the_answer_and_its_proof() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(14);
    let [fr, en] = open(&shown);
    assert_eq!(
        (fr.name.as_str(), fr.word.as_str()),
        ("Point 14", "à vérifier")
    );
    assert_eq!(fr.title, "Le menu reste ouvert après un choix");
    // The title is not said twice.
    let asked = fr.asked.unwrap();
    assert!(
        asked
            .whole
            .starts_with("Toi : Quand je choisis une page, le menu doit se fermer."),
        "{}",
        asked.whole
    );
    // Its picture is listed apart, not drawn in the words.
    assert!(!asked.whole.contains("!["), "{}", asked.whole);
    assert!(!en.asked.unwrap().whole.contains("!["));
    assert_eq!(fr.pictures.len(), 1);
    assert_eq!(fr.place.unwrap().text, "menu.tsx, ligne 61");
    assert_eq!(en.place.unwrap().text, "menu.tsx, line 61");
    // The proof is not in the answer too.
    let answer = fr.answer.unwrap();
    assert_eq!(answer.text, "Le choix de la langue ferme aussi le menu.");
    assert_eq!(fr.answer_title, "Réponse de Dev");
    assert_eq!(en.answer_title, "Answer from Dev");
    let proof = fr.proof.unwrap();
    assert_eq!(proof.0, "Preuve");
    assert_eq!(proof.1, "Test « ferme après la langue »");
    assert_eq!(fr.sent_back, None);
    assert_eq!(fr.opinion, None);
    assert_eq!(labels(&fr.main), ["C'est bon", "À refaire"]);
    assert_eq!(labels(&en.main), ["It is good", "Do it again"]);
    assert_eq!(fr.main[0].look, BtnKind::Primary);
    assert!(fr.menu.is_empty());
}

#[test]
fn what_the_agent_thinks_is_never_the_opinion_of_the_human() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(14);
    let [fr, en] = open(&shown);
    let agent = fr.agent.unwrap();
    assert_eq!(agent.text, "Relecteur trouve que c'est fait");
    assert_eq!(
        agent.note.as_deref(),
        Some("Essayé au doigt et au clavier.")
    );
    assert_eq!(en.agent.unwrap().text, "Relecteur finds it done");
    assert_eq!(fr.state, RequestState::ToCheck);
    assert_eq!(fr.criteria.len(), 1);
}

#[test]
fn a_criterion_of_a_request_names_the_other_points_only() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(14);
    let [fr, en] = open(&shown);
    assert_eq!(
        fr.criteria[0].points,
        Some(("Point 11".to_owned(), vec![11]))
    );
    assert_eq!(
        en.criteria[0].points,
        Some(("Point 11".to_owned(), vec![11]))
    );
    shown.select(12);
    let [fr, _] = open(&shown);
    assert_eq!(fr.criteria[0].points, None);
}

#[test]
fn a_second_review_begins_with_what_was_sent_back() {
    let shown = Shown::new(MockGuide::Again);
    let [fr, en] = open(&shown);
    assert_eq!(fr.number, 14);
    assert_eq!((&fr.asked, &en.asked), (&None, &None));
    assert_eq!(
        fr.sent_back.unwrap().whole,
        "Toi : il reste ouvert si je choisis la langue."
    );
    assert_eq!(
        en.sent_back.unwrap().whole,
        "You: il reste ouvert si je choisis la langue."
    );
}

#[test]
fn the_form_replaces_the_buttons_and_keeps_its_text_when_the_human_looks_elsewhere() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(14);
    let point = shown.card.points.iter().find(|p| p.id == 14).unwrap();
    shown.writing.start_note(point);
    shown.writing.type_note(14, "il reste ouvert");
    let [fr, en] = open(&shown);
    let form = fr.form.unwrap();
    assert_eq!(form.text, "il reste ouvert");
    assert_eq!(
        (form.save.as_str(), form.cancel.as_str()),
        ("Noter", "Annuler")
    );
    assert_eq!(form.foot, "Part avec « Demander des corrections ».");
    assert_eq!(en.form.unwrap().text, "il reste ouvert");
    assert!(fr.main.is_empty());
    shown.narrow = true;
    let [fr, _] = open(&shown);
    assert_eq!(fr.form.unwrap().foot, "Part avec « Corrections ».");
    shown.select(12);
    assert_eq!(open(&shown)[0].form, None);
    shown.select(14);
    assert_eq!(
        open(&shown)[0].form.as_ref().unwrap().text,
        "il reste ouvert"
    );
}

#[test]
fn a_note_shows_at_once_and_can_be_taken_back() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(14);
    shown.writing.type_note(14, " il reste ouvert ");
    let judgement = shown.writing.redo(14, None);
    assert_eq!(judgement.note.as_deref(), Some("il reste ouvert"));
    // Before the service answers.
    let [fr, en] = open(&shown);
    assert_eq!(
        fr.opinion.unwrap().whole,
        "Toi, à l'instant : il reste ouvert"
    );
    assert_eq!(labels(&fr.main), ["Modifier", "Annuler"]);
    // One write at a time: a second one could reach the service before the first.
    assert!(fr.main.iter().all(|gesture| !gesture.enabled));
    assert!(!en.offers(PointGesture::Recheck) && !en.offers(PointGesture::Complete));
    assert_eq!(en.opinion.unwrap().whole, "You, just now: il reste ouvert");
    let point = shown.card.points.iter().find(|p| p.id == 14).unwrap();
    shown.writing.start_note(point);
    assert_eq!(shown.writing.note(14), None);
    // And after.
    shown.judge(14, &judgement);
    let [fr, _] = open(&shown);
    assert_eq!(
        fr.opinion.unwrap().whole,
        "Toi, à l'instant : il reste ouvert"
    );
    assert_eq!(labels(&fr.main), ["Modifier", "Annuler"]);
    assert!(fr.main.iter().all(|gesture| gesture.enabled));
    let point = shown.card.points.iter().find(|p| p.id == 14).unwrap();
    shown.writing.start_note(point);
    assert_eq!(shown.writing.note(14), Some("il reste ouvert"));
    shown.writing.close_note(14);

    shown.writing.look_again(14);
    shown.client.restore_point(&shown.task, 14).unwrap();
    shown.writing.judgement_in(14);
    shown.read_again();
    let [fr, _] = open(&shown);
    assert_eq!((fr.state, fr.opinion), (RequestState::ToCheck, None));
}

#[test]
fn a_good_request_can_be_looked_at_again() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(11);
    let [fr, en] = open(&shown);
    assert_eq!(labels(&fr.main), ["À refaire"]);
    assert_eq!(labels(&fr.menu), ["Regarder à nouveau"]);
    assert_eq!(labels(&en.menu), ["Look again"]);
    assert!(fr.offers(PointGesture::Recheck) && !fr.offers(PointGesture::Good));
}

#[test]
fn a_request_without_an_answer_has_nothing_to_judge() {
    let shown = Shown::new(MockGuide::Approve);
    let [fr, en] = open(&shown);
    assert_eq!(fr.number, 16);
    assert_eq!((fr.answer, fr.proof), (None, None));
    assert_eq!(fr.answer_title, "Aucun agent n'a répondu à ce point");
    assert_eq!(en.answer_title, "No agent answered this point");
    assert!(fr.main.is_empty() && fr.menu.is_empty());
}

#[test]
fn one_dark_button_at_a_time() {
    let mut shown = Shown::new(MockGuide::First);
    shown.writing.panel = Some(Panel::Corrections);
    assert_eq!(open(&shown)[0].main[0].look, BtnKind::Secondary);
}
