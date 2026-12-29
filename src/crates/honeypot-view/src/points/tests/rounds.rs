//! A point alone.

use honeypot_core::projection::{PointRound, PointView, TaskPoint};
use honeypot_core::{Actor, AgentRef, ItemStatus, PrivatePoint};

use super::sample::*;
use crate::points::*;

fn opened(point: &TaskPoint) -> [OpenPoint; 2] {
    let task = task(vec![point.clone()]);
    both(|| open_point(&Sight::new(&task, noon()), &task.points[0]))
}

#[test]
fn a_point_done_twice_tells_both_rounds() {
    let task = every_state();
    let [fr, en] = both(|| open_point(&Sight::new(&task, noon()), &task.points[0]));
    assert_eq!((&*fr.title, &*fr.task), ("Point 11", "Menu sur mobile"));
    assert_eq!([&*fr.asked, &*en.asked], ["Ta demande", "Your request"]);
    let hour = |minutes| both(|| clock(ago(minutes)));
    let [h, _] = hour(YESTERDAY + 60);
    assert_eq!(fr.asked_at, format!("Toi, hier à {h}"));

    let [one, two] = &fr.rounds[..] else {
        panic!("two rounds")
    };
    assert_eq!((&*one.title, &*two.title), ("Tour 1", "Tour 2"));
    let ([h, _], [_, e]) = (hour(YESTERDAY - 20), hour(YESTERDAY - 60));
    let answer = one.answer.as_ref().unwrap();
    assert_eq!(answer.head, format!("Dev, hier à {h}"));
    assert_eq!(answer.title, "Réponse de Dev");
    // Nothing to show: nothing is called a proof.
    assert_eq!(answer.proof, None);
    let opinion = en.rounds[0].opinion.as_ref().unwrap();
    assert_eq!(opinion.text, format!("You, yesterday at {e}: to do again."));
    assert_eq!(opinion.note.as_deref(), Some("Pas sur téléphone."));

    let answer = two.answer.as_ref().unwrap();
    assert_eq!(answer.text, "Échap ferme le menu partout.");
    let (title, proof) = answer.proof.as_ref().unwrap();
    assert_eq!(title, "Preuve");
    assert!(proof.starts_with("`npm test` : 48") && proof.ends_with("apres.png)"));
    assert_eq!(answer.pictures[0].file, "apres.png");
    assert_eq!(answer.pictures[0].label, "image 1");
    assert_eq!((&two.opinion, &two.waiting), (&None, &None));
}

#[test]
fn a_request_its_title_says_whole_is_known() {
    let titled = |text: &str| {
        let point = TaskPoint::new(1, noon(), text, false);
        opened(&point)[0].titled
    };
    assert!(titled("The menu stays open.\n"));
    assert!(!titled("The menu stays open.\nOn a phone."));
    assert!(!titled("The menu stays open.\n![a](files/a.png)"));
}

#[test]
fn a_round_without_an_answer_says_where_it_is() {
    let task = every_state();
    let waiting = both(|| {
        [2, 3, 4].map(|ix| {
            let open = open_point(&Sight::new(&task, noon()), &task.points[ix]);
            open.rounds[0].waiting.clone().unwrap()
        })
    });
    assert!(waiting[0][0].starts_with("Dev s'est arrêté à"));
    assert_eq!(waiting[0][1], "Pas encore lu");
    assert_eq!(waiting[0][2], "Dev y travaille depuis 6 min");
    assert_eq!(waiting[1][2], "Dev has been working on it for 6 min");
}

#[test]
fn an_older_service_still_shows_the_answer() {
    let mut point = point(1, "Ancien");
    point.item.status = ItemStatus::Done;
    point.item.log = vec![said(20, Some(ItemStatus::Done), Some("Fait."))];
    let [fr, _] = opened(&point);
    assert_eq!(fr.rounds.len(), 1);
    assert_eq!(fr.rounds[0].answer.as_ref().unwrap().text, "Fait.");
    assert_eq!(fr.rounds[0].sent, None);
}

#[test]
fn a_block_of_code_is_never_cut_and_a_silent_agent_said_it_is_done() {
    let text = |answer: Option<&str>| {
        let mut point = point(1, "Un");
        point.item.status = ItemStatus::Done;
        point.rounds = vec![answered(30, 20, answer)];
        let [fr, _] = opened(&point);
        fr.rounds[0].answer.clone().unwrap()
    };
    let block = "```\nun\n\n`deux`\n```";
    assert_eq!(
        (&*text(Some(block)).text, text(Some(block)).proof),
        (block, None)
    );
    assert_eq!(text(None).text, "c'est fait");
    let picture = text(Some("![Après](attachments/a.png)"));
    assert_eq!(picture.text, "c'est fait");
    assert_eq!(picture.proof.unwrap().1, "![Après](attachments/a.png)");
    // Two paragraphs of words are an answer, not a proof.
    let words = "Le menu est plus court.\n\nLe pied de page aussi.";
    assert_eq!(
        (&*text(Some(words)).text, text(Some(words)).proof),
        (words, None)
    );
}

#[test]
fn another_agent_that_looked_is_named() {
    let mut round = answered(30, 20, Some("Fait."));
    round.answer.as_mut().unwrap().checked_by = Some(Actor::Agent(AgentRef {
        execution: "x-1".into(),
        agent: "reader".into(),
    }));
    let mut point = point(1, "Un");
    point.item.status = ItemStatus::Done;
    point.rounds = vec![round];
    let checked = opened(&point).map(|p| p.rounds[0].answer.clone().unwrap().checked);
    let checked = checked.map(Option::unwrap);
    assert_eq!(checked, ["Revue faite par Reader", "Reviewed by Reader"]);
}

#[test]
fn a_dropped_point_says_why_or_where_it_went() {
    let task = every_state();
    let ended = |p: &PointView| open_point(&Sight::new(&task, noon()), p).ended.unwrap();
    let mut point = task.points[8].clone();
    let words = both(|| ended(&point));
    assert_eq!(words[0], "Écarté : Le client la garde.");
    point.point.item.log.clear();
    assert_eq!(both(|| ended(&point)), ["Écarté", "Dropped"]);
    point.point.moved_to = Some("t-2".into());
    assert_eq!(
        both(|| ended(&point)),
        ["Parti dans une autre tâche", "Moved to another task"]
    );
    // The screen knows that task: it is named, in the row too.
    let mut other = super::sample::task(Vec::new());
    other.id = "t-2".into();
    other.title = "Adresses".into();
    let sight = || Sight {
        tasks: std::slice::from_ref(&other),
        ..Sight::new(&task, noon())
    };
    let named = ["Parti dans « Adresses »", "Moved to “Adresses”"];
    assert_eq!(both(|| open_point(&sight(), &point).ended.unwrap()), named);
    assert_eq!(both(|| point_row(&sight(), &point).line.unwrap()), named);
}

#[test]
fn a_point_nobody_received_and_one_for_the_human_have_no_round() {
    let [fr, _] = opened(&point(3, "Trois"));
    assert_eq!(fr.rounds, []);
    let task = task(Vec::new());
    let mine = PrivatePoint {
        id: "p-1".into(),
        at: ago(30),
        text: "Demander".into(),
        place: Some(Box::new(code(4, 4))),
    };
    let [fr, en] = both(|| open_private(&Sight::new(&task, noon()), &mine));
    assert_eq!([&*fr.title, &*en.title], ["Pour moi", "For me"]);
    assert_eq!(fr.place.unwrap().text, "menu.tsx, ligne 4");
    assert!(fr.gestures.offers(PointGesture::Share));
}

#[test]
fn a_round_of_an_agent_that_took_it_alone_names_no_sending() {
    let mut point = point(1, "Un");
    point.item.status = ItemStatus::Doing;
    point.rounds = vec![PointRound {
        agent: None,
        sent_at: None,
        worker: Some(dev()),
        ..received(3)
    }];
    let [fr, _] = opened(&point);
    assert_eq!(fr.rounds[0].sent, None);
    assert_eq!(
        fr.rounds[0].waiting.as_deref(),
        Some("Dev l'a reçu, pas encore commencé")
    );
}

#[test]
fn the_request_keeps_each_picture_once_in_order() {
    let point = TaskPoint::new(
        1,
        noon(),
        "Menu\n![before](attachments/a.png)\n![after](attachments/b.png)\n![again](attachments/a.png)",
        false,
    );
    let [fr, en] = opened(&point);
    for request in [fr, en] {
        let files = request
            .pictures
            .iter()
            .map(|p| p.file.as_str())
            .collect::<Vec<_>>();
        assert_eq!(files, ["a.png", "b.png"]);
    }
}
