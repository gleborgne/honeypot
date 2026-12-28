//! The choices, the decision that leaves, and the sentence after it, against the demo.

use super::*;
use honeypot_client::Decided;
use honeypot_core::OpenChoice;

fn ask(shown: &Shown) -> [OpenPointsPanel; 2] {
    shown.both(|review| match approve(review) {
        Approval::Ask(panel) => panel,
        Approval::Send(decision) => panic!("{decision:?}"),
    })
}

fn choices(panel: &OpenPointsPanel) -> Vec<(OpenChoice, &str, &str)> {
    let choices = panel.choices.iter();
    choices
        .map(|c| (c.choice, c.label.as_str(), c.detail.as_str()))
        .collect()
}

fn decide(shown: &Shown, choice: Option<OpenChoice>) -> Decided {
    let decision = shown.review().decision(choice);
    let decided = shown.client.approve_review(&shown.request, &decision);
    decided.unwrap()
}

#[test]
fn one_open_point_asks_for_one_of_four_choices() {
    let shown = Shown::new(MockGuide::Approve);
    let [fr, en] = ask(&shown);
    assert_eq!(fr.title, "Le point 16 est à reprendre");
    assert_eq!(en.title, "Point 16 is to resume");
    assert_eq!(
        choices(&fr),
        [
            (
                OpenChoice::SendBack,
                "Le renvoyer à Dev",
                "La tâche continue, avec ce seul point"
            ),
            (
                OpenChoice::NewTask,
                "En faire une tâche de suite",
                "Approuve celle-ci et garde le point à part"
            ),
            (
                OpenChoice::MarkDone,
                "Marquer comme traités et approuver",
                "Valide les points encore ouverts"
            ),
            (
                OpenChoice::Accept,
                "Approuver quand même",
                "Le point est écarté, avec ce choix écrit"
            ),
        ]
    );
    assert_eq!(en.choices[0].label, "Send it back to Dev");
    assert_eq!(
        (fr.back.as_str(), fr.note),
        ("Revenir à la relecture", None)
    );
}

#[test]
fn approve_and_close_says_which_choices_close_the_task() {
    let mut shown = Shown::new(MockGuide::Approve);
    shown.writing.panel = Some(Panel::OpenPoints { closes: true });
    let [fr, en] = ask(&shown);
    let details = |panel: &OpenPointsPanel| -> Vec<String> {
        panel.choices.iter().map(|c| c.detail.clone()).collect()
    };
    assert_eq!(
        details(&fr),
        [
            "La tâche continue, avec ce seul point",
            "Approuve celle-ci et garde le point à part, puis la tâche est fermée",
            "Valide les points encore ouverts, puis la tâche est fermée",
            "Le point est écarté, avec ce choix écrit, puis la tâche est fermée",
        ]
    );
    assert!(details(&en)[2].ends_with(", then the task is closed"));
    shown.writing.panel = Some(Panel::OpenPoints { closes: false });
    assert!(!details(&ask(&shown)[0])[1].contains("fermée"));
}

#[test]
fn approval_distinguishes_unsent_points_from_completed_requests() {
    let mut shown = Shown::new(MockGuide::First);
    shown.guide.open_points.retain(|id| {
        shown
            .card
            .points
            .iter()
            .any(|p| p.is(*id) && p.state == honeypot_core::projection::PointState::Available)
    });
    let [fr, en] = ask(&shown);
    assert!(fr.title.contains("envoyé"));
    assert!(en.title.contains("never sent"));
    assert!(fr.note.unwrap().contains("déjà traitées"));
    shown.guide.open_points.clear();
    assert!(open_points_panel(&shown.review()).is_none());
}

#[test]
fn several_open_points_take_one_choice_together() {
    let mut shown = Shown::new(MockGuide::First);
    shown.narrow = true;
    let [fr, en] = ask(&shown);
    assert_eq!(
        fr.title,
        "Les points 15 et 17 n'ont pas été envoyés à un agent"
    );
    assert_eq!(en.title, "Points 15 and 17 were never sent to an agent");
    assert_eq!(fr.choices[0].label, "Les renvoyer à Dev");
    assert_eq!(en.choices[0].label, "Send them back to Dev");
    // Approving is not only about them.
    assert_eq!(
        fr.note.as_deref(),
        Some("Approuver valide aussi les 3 demandes déjà traitées qui restent à vérifier.")
    );
    assert_eq!(fr.back, "Fermer");
}

#[test]
fn a_request_to_do_again_is_an_open_point_at_once() {
    let mut shown = Shown::new(MockGuide::Approve);
    shown.writing.type_note(12, "non");
    let _ = shown.writing.redo(12, None);
    assert_eq!(ask(&shown)[0].title, "Les points 12 et 16 sont ouverts");
    shown.writing.look_again(12);
    assert_eq!(ask(&shown)[0].title, "Le point 16 est à reprendre");
}

#[test]
fn without_open_points_the_approval_leaves_at_once() {
    let mut shown = Shown::new(MockGuide::WithoutPoints);
    shown.code = Some(ReviewCode {
        revision: Some("abc".into()),
        ..ReviewCode::default()
    });
    shown.documents.insert("plan".into(), 2);
    let Approval::Send(decision) = approve(&shown.review()) else {
        panic!("no point is open");
    };
    assert_eq!(decision.words.seen.as_deref(), Some("abc"));
    assert_eq!(decision.words.message, None);
    assert_eq!(decision.documents["plan"], 2);
    assert_eq!((decision.open, decision.draft), (None, Some(0)));
    let decided = shown.client.approve_review(&shown.request, &decision);
    let after = shown.both(|review| after_approval(review, decided.as_ref().unwrap()).text);
    assert_eq!(after, ["C'est approuvé.", "It is approved."]);
}

#[test]
fn each_choice_says_what_it_did() {
    let shown = Shown::new(MockGuide::Approve);
    let decided = decide(&shown, Some(OpenChoice::NewTask));
    let [fr, en] = shown.both(|review| after_approval(review, &decided));
    assert_eq!(
        fr.text,
        "C'est approuvé. Le point 16 part dans une tâche de suite."
    );
    assert_eq!(
        en.text,
        "It is approved. Point 16 goes to a follow-up task."
    );
    assert_eq!(fr.opens.unwrap().0, "Ouvrir la tâche de suite");
    let late = Decided {
        follow_up: None,
        ..decided
    };
    let [fr, _] = shown.both(|review| after_approval(review, &late));
    assert!(fr.text.contains("n'est pas encore créée"), "{}", fr.text);
    assert_eq!(fr.opens, None);

    let shown = Shown::new(MockGuide::Approve);
    let decided = decide(&shown, Some(OpenChoice::Accept));
    let [fr, _] = shown.both(|review| after_approval(review, &decided));
    assert_eq!(fr.text, "C'est approuvé. Le point 16 est écarté.");

    let shown = Shown::new(MockGuide::Approve);
    let decided = decide(&shown, Some(OpenChoice::SendBack));
    let [fr, en] = shown.both(|review| after_approval(review, &decided));
    assert_eq!(fr.text, "Le point 16 repart chez Dev. La tâche continue.");
    assert_eq!(en.text, "Point 16 goes back to Dev. The task goes on.");
    assert!(fr.goes_on);
}

#[test]
fn an_approval_says_what_nobody_looked_at() {
    let shown = Shown::new(MockGuide::First);
    let decided = decide(&shown, Some(OpenChoice::Accept));
    let [fr, en] = shown.both(|review| after_approval(review, &decided).text);
    assert_eq!(
        fr,
        "C'est approuvé, avec 3 demandes que tu n'as pas vues. Les points 15 et 17 sont écartés."
    );
    assert_eq!(
        en,
        "It is approved, with 3 requests you did not look at. Points 15 and 17 are dropped."
    );
}

#[test]
fn the_corrections_leave_with_what_the_panel_showed() {
    let mut shown = Shown::new(MockGuide::Corrections);
    shown.redo(14, "il reste ouvert");
    let decision = shown.review().decision(None);
    assert_eq!(decision.words.comments.len(), 3);
    assert_eq!(decision.draft, Some(4));
    let sent = (shown.client).ask_corrections(&shown.task, &shown.request, None, &decision);
    sent.unwrap();
    let [fr, en] = shown.both(|review| after_corrections(review).text);
    assert_eq!(
        fr,
        "Tes corrections sont parties, avec 4 points. La tâche continue."
    );
    assert_eq!(
        en,
        "Your changes are sent, with 4 points. The task goes on."
    );
    shown.writing.sent(None);
    assert!(shown.writing.message.is_empty() && shown.writing.comments.is_empty());
    // The empty draft of the service is the one it expects.
    assert_eq!(shown.writing.to_save(), None);
    let draft = shown.client.review_draft(&shown.task).unwrap();
    assert_eq!(draft.revision, shown.writing.revision());
}

#[test]
fn points_sent_back_leave_without_the_words_nobody_sees() {
    let mut shown = Shown::new(MockGuide::Corrections);
    shown.writing.message = "Entre nous".into();
    let (message, comments) = ("Entre nous".to_owned(), shown.writing.comments.clone());
    assert!(!comments.is_empty());

    let alone = shown.review().decision(Some(OpenChoice::SendBack));
    assert_eq!(alone.words.message, None);
    assert_eq!(alone.words.comments, []);
    assert_eq!(alone.draft, None, "the service would empty it");
    shown.writing.panel = Some(Panel::OpenPoints { closes: false });
    shown.writing.sent(alone.open);
    assert_eq!(shown.writing.panel, None);
    assert_eq!(shown.writing.message, message);
    assert_eq!(shown.writing.comments, comments);

    // The corrections show them before they leave.
    let all = shown.review().decision(None);
    assert_eq!(all.words.message, Some(message));
    assert_eq!(all.words.comments, comments.notes());
    assert!(all.draft.is_some());
    shown.writing.sent(all.open);
    assert_eq!(shown.writing.message, "");
}
