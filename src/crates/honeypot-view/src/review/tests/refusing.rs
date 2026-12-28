use super::*;
use honeypot_client::ClientError;

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.to_owned(),
        message: "words of the service".to_owned(),
    }
}

fn ways(refusal: &Refusal) -> Vec<Way> {
    refusal.buttons.iter().map(|b| b.way).collect()
}

/// The text in both languages, and what can be done.
fn say(shown: &Shown, asked: Answering, error: &ClientError) -> ([String; 2], Vec<Way>) {
    let [fr, en] = shown.both(|review| refusal(review, asked, error));
    let ways = ways(&fr);
    ([fr.text, en.text], ways)
}

#[test]
fn every_refusal_has_its_words_and_a_way_out() {
    let shown = Shown::new(MockGuide::Approve);
    let cases: [(&str, Answering, &str, &[Way]); 10] = [
        (
            "open_points",
            Answering::Approve,
            "Des points",
            &[Way::Choose],
        ),
        (
            "nothing_open",
            Answering::Approve,
            "Plus aucun point",
            &[Way::Look],
        ),
        (
            "draft_changed",
            Answering::Corrections,
            "Ta relecture a changé sur un autre appareil.",
            &[Way::TakeOther, Way::KeepMine],
        ),
        (
            "code_changed",
            Answering::Approve,
            "Le code a changé",
            &[Way::Look, Way::SendAnyway],
        ),
        (
            "hand_edits",
            Answering::Approve,
            "Le code a changé",
            &[Way::Look, Way::SendAnyway],
        ),
        (
            "code_gone",
            Answering::Diff,
            "Le code d'alors n'est plus là.",
            &[Way::WholeCode],
        ),
        (
            "unknown_request",
            Answering::Approve,
            "Cette relecture n'attend plus de réponse.",
            &[Way::Leave],
        ),
        (
            "already_answered",
            Answering::Approve,
            "Cette relecture n'attend plus de réponse.",
            &[Way::Leave],
        ),
        (
            "review_stops",
            Answering::Corrections,
            "Ici, des corrections arrêteraient le travail",
            &[Way::Choose, Way::Close],
        ),
        (
            "invalid_points",
            Answering::Corrections,
            "Rien à envoyer",
            &[Way::Write],
        ),
    ];
    for (code, asked, words, expected) in cases {
        let ([fr, en], ways) = say(&shown, asked, &refused(code));
        assert!(fr.starts_with(words), "{code}: {fr}");
        assert_ne!(fr, en, "{code}");
        assert_eq!(ways, expected, "{code}");
    }
}

#[test]
fn the_buttons_name_what_leaves_with_the_new_code() {
    let shown = Shown::new(MockGuide::First);
    let label = |asked| {
        let [fr, _] = shown.both(|review| refusal(review, asked, &refused("code_changed")));
        fr.buttons[1].label.clone()
    };
    assert_eq!(label(Answering::Approve), "Approuver avec ces changements");
    assert_eq!(
        label(Answering::Corrections),
        "Envoyer avec ces changements"
    );
}

#[test]
fn an_unknown_refusal_keeps_its_own_words() {
    let shown = Shown::new(MockGuide::First);
    let (texts, ways) = say(
        &shown,
        Answering::Approve,
        &ClientError::Unavailable("off".into()),
    );
    assert!(texts.iter().all(|text| !text.is_empty()));
    assert_eq!(ways, [Way::Retry, Way::Close]);
}

#[test]
fn a_review_that_leads_to_no_correction_offers_none() {
    let mut shown = Shown::new(MockGuide::Approve);
    shown.writing.panel = Some(Panel::Corrections);
    shown.writing.refused(&refused("review_stops"));
    assert_eq!(shown.writing.panel, None);
    let foot = foot(&shown.review());
    assert!(!foot.corrections.enabled && foot.corrections.why.is_some());
    let panel = open_points_panel(&shown.review()).unwrap();
    assert_eq!(panel.choices.len(), 3);
}

#[test]
fn the_refusals_of_the_demo_are_understood() {
    let shown = Shown::new(MockGuide::Approve);
    let decision = shown.review().decision(None);
    let error = shown.client.approve_review(&shown.request, &decision);
    let (_, ways) = say(&shown, Answering::Approve, &error.unwrap_err());
    assert_eq!(ways, [Way::Choose]);
    let error = (shown.client).approve_review(&"req-other".into(), &decision);
    let (_, ways) = say(&shown, Answering::Approve, &error.unwrap_err());
    assert_eq!(ways, [Way::Leave]);
}

#[test]
fn a_run_that_still_ends_was_approved() {
    assert!(is_approved(&refused("still_finishing")));
    assert!(!is_approved(&refused("execution_active")));
    let shown = Shown::new(MockGuide::Approve);
    let (_, ways) = say(&shown, Answering::Close, &refused("still_finishing"));
    assert_eq!(ways, [Way::Retry, Way::Close]);
}
