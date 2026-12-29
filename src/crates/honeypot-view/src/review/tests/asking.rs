//! The bottom of the review and the panel of the corrections.

use super::*;
use crate::style::BtnKind;

fn text(shown: &Shown) -> [Option<String>; 2] {
    shown.both(|review| foot(review).text)
}

fn says(words: [&str; 2]) -> [Option<String>; 2] {
    words.map(|words| Some(words.to_owned()))
}

fn looks(shown: &Shown) -> (BtnKind, BtnKind) {
    let foot = foot(&shown.review());
    (foot.approve.look, foot.corrections.look)
}

fn panel(shown: &Shown) -> [CorrectionsPanel; 2] {
    shown.both(corrections_panel)
}

fn lines(panel: &CorrectionsPanel) -> Vec<&str> {
    panel.leaving.iter().map(|l| l.text.as_str()).collect()
}

#[test]
fn the_bottom_says_what_approving_accepts() {
    let mut shown = Shown::new(MockGuide::First);
    assert_eq!(
        text(&shown),
        says([
            "Il reste 3 demandes à vérifier. Approuver les accepte.",
            "3 requests are left to review. Approving accepts them.",
        ])
    );
    assert_eq!(looks(&shown), (BtnKind::Secondary, BtnKind::Secondary));
    // Nothing moves under the hands of who writes a note.
    shown.writing.type_note(12, "");
    assert_eq!(
        text(&shown),
        says([
            "Il reste 3 demandes à vérifier.",
            "3 requests are left to review."
        ])
    );
}

#[test]
fn a_request_to_do_again_makes_the_corrections_the_main_button() {
    let shown = Shown::new(MockGuide::Redo);
    assert_eq!(
        text(&shown),
        says([
            "1 correction partira. 2 demandes resteront à vérifier.",
            "1 correction will leave. 2 requests will stay to review.",
        ])
    );
    assert_eq!(looks(&shown), (BtnKind::Secondary, BtnKind::Primary));
}

#[test]
fn everything_seen_makes_the_approval_the_main_button() {
    let shown = Shown::new(MockGuide::Approve);
    assert_eq!(
        text(&shown),
        says(["Le point 16 est à reprendre.", "Point 16 is to resume."])
    );
    assert_eq!(looks(&shown), (BtnKind::Primary, BtnKind::Secondary));
    let bare = Shown::new(MockGuide::WithoutPoints);
    assert_eq!(text(&bare), [None, None]);
    assert_eq!(looks(&bare), (BtnKind::Primary, BtnKind::Secondary));

    let mut again = Shown::new(MockGuide::Again);
    for id in [14, 12, 16] {
        again.good(id);
    }
    // The points 15 and 17 stay open.
    assert_eq!(
        text(&again),
        says([
            "Les points 15 et 17 n'ont pas été envoyés à un agent.",
            "Points 15 and 17 were never sent to an agent."
        ])
    );
}

#[test]
fn the_buttons_are_short_on_a_phone_and_wait_for_the_opinion_on_its_way() {
    let mut shown = Shown::new(MockGuide::First);
    shown.narrow = true;
    let labels = |foot: Foot| (foot.approve.label, foot.corrections.label);
    let [fr, en] = shown.both(|review| labels(foot(review)));
    assert_eq!(fr, ("Approuver".into(), "Corrections".into()));
    assert_eq!(en, ("Approve".into(), "Changes".into()));
    let _ = shown.writing.good(12, None);
    let off = foot(&shown.review());
    assert!(!off.approve.enabled && !off.corrections.enabled);
    shown.writing.judgement_in(12);
    assert!(foot(&shown.review()).approve.enabled);
}

#[test]
fn an_agent_that_asks_for_changes_is_heard_before_the_approval() {
    let mut shown = Shown::new(MockGuide::WithoutPoints);
    let verdict = shown.verdict.clone().unwrap_or_else(|| {
        let inbox = shown.client.inbox().unwrap();
        let verdicts = inbox.into_iter().find_map(|d| match d.body {
            DecisionBody::DiffReview { verdict, .. } => verdict,
            _ => None,
        });
        verdicts.expect("a verdict in the demo")
    });
    shown.verdict = Some(VerdictView {
        kind: honeypot_client::VerdictKind::ChangesRequested,
        points: vec!["Le menu perd le focus".into()],
        ..verdict.clone()
    });
    let [fr, en] = shown.both(foot);
    let notice = fr.notice.unwrap();
    assert!(notice.contains("Le menu perd le focus"), "{notice}");
    assert_eq!(fr.approve.label, "Approuver quand même");
    assert_eq!(en.approve.label, "Approve anyway");
    assert!(fr.approve_anyway);
    assert_eq!(looks(&shown), (BtnKind::Secondary, BtnKind::Primary));

    shown.verdict = Some(VerdictView {
        kind: honeypot_client::VerdictKind::Approved,
        ..verdict
    });
    let [fr, _] = shown.both(foot);
    assert!(!fr.approve_anyway);
    assert_eq!((fr.notice, fr.approve.label), (None, "Approuver".into()));

    shown.verdict = None;
    let [fr, en] = shown.both(foot);
    assert_eq!(
        fr.notice.as_deref(),
        Some("Aucun agent n'a relu ce travail.")
    );
    assert_eq!(en.approve.label, "Approve");
    assert_eq!(looks(&shown).0, BtnKind::Primary);
}

#[test]
fn the_menu_holds_the_other_gestures() {
    let shown = Shown::new(MockGuide::First);
    let [fr, _] = shown.both(|review| foot(review).menu);
    let labels: Vec<_> = fr.iter().map(|l| (l.label.as_str(), l.danger)).collect();
    assert_eq!(
        labels,
        [
            ("Copier comme description de PR", false),
            ("Rejeter et revenir au point de reprise", true)
        ]
    );
    let nowhere = Review {
        rollback: false,
        ..shown.review()
    };
    assert_eq!(foot(&nowhere).menu.len(), 1);
}

#[test]
fn the_corrections_show_all_that_leaves() {
    let shown = Shown::new(MockGuide::Corrections);
    let [fr, en] = panel(&shown);
    assert_eq!(fr.title, "Demander des corrections");
    assert_eq!(fr.also, "Partent aussi");
    let fr_lines = lines(&fr);
    assert_eq!(fr_lines[0], "3 remarques dans le code");
    assert!(
        fr_lines[1].starts_with("1 passage de « "),
        "{}",
        fr_lines[1]
    );
    assert_eq!(fr_lines[2], "Points 15 et 17, gardés pour ta relecture");
    let en_lines = lines(&en);
    assert_eq!(en_lines[0], "3 comments on the code");
    assert_eq!(en_lines[2], "Points 15 and 17, kept for your review");
    assert_eq!(
        fr.stays.as_deref(),
        Some("Les 3 demandes non vues restent à vérifier au passage suivant.")
    );
    assert_eq!(
        en.stays.as_deref(),
        Some("The 3 requests you did not look at stay to review next time.")
    );
    assert!(fr.can_send && fr.write_first);
    assert_eq!(fr.send, "Envoyer les corrections");
    assert_eq!(
        shown.writing.message,
        "Garde l'ancien raccourci en plus du nouveau"
    );
}

#[test]
fn a_request_to_do_again_leaves_with_its_note() {
    let mut shown = Shown::new(MockGuide::Redo);
    let [fr, en] = panel(&shown);
    assert_eq!(lines(&fr), ["Point 14, à refaire"]);
    assert_eq!(lines(&en), ["Point 14, to do again"]);
    assert_eq!(
        fr.leaving[0].note.as_deref(),
        Some("il reste ouvert si je choisis la langue.")
    );
    assert!(!fr.write_first && fr.can_send);
    shown.redo(16, "rien n'est lu");
    let [fr, _] = panel(&shown);
    assert_eq!(fr.leaving[1].note.as_deref(), Some("rien n'est lu"));
}

#[test]
fn corrections_without_any_word_do_not_leave() {
    let mut shown = Shown::new(MockGuide::First);
    let [fr, en] = panel(&shown);
    assert!(fr.write_first && !fr.can_send && fr.leaving.is_empty());
    assert!(fr.why.unwrap().starts_with("Rien à envoyer"));
    assert!(en.why.unwrap().starts_with("Nothing to send"));
    shown.writing.message = "Encore un effort".into();
    let [fr, _] = panel(&shown);
    assert!(fr.can_send && fr.why.is_none());
}
