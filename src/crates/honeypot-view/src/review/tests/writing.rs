//! What two devices write in the same review.

use super::*;
use honeypot_client::ClientError;
use honeypot_client::points::DraftSaved;
use honeypot_core::ReviewDraft;

use crate::review_comments::ReviewComments;

fn save(shown: &mut Shown) {
    let draft = shown.writing.to_save().expect("something to save");
    let saved = shown.client.save_review_draft(&shown.task, &draft);
    shown.writing.saved(saved.unwrap());
}

/// Another device writes.
fn elsewhere(shown: &Shown, message: &str) -> ReviewDraft {
    let mut draft = shown.client.review_draft(&shown.task).unwrap();
    draft.message = message.into();
    match shown.client.save_review_draft(&shown.task, &draft).unwrap() {
        DraftSaved::Saved(draft) => draft,
        DraftSaved::Changed(draft) => panic!("{draft:?}"),
    }
}

#[test]
fn the_message_and_the_comments_come_back() {
    let mut shown = Shown::new(MockGuide::Corrections);
    assert_eq!(shown.writing.comments.len(), 3);
    assert_eq!(shown.writing.to_save(), None);
    shown.writing.message = "Autre chose".into();
    save(&mut shown);
    assert_eq!(shown.writing.to_save(), None);
    let draft = shown.client.review_draft(&shown.task).unwrap();
    let again = Writing::open(&shown.guide, draft);
    assert_eq!(again.message, "Autre chose");
    assert_eq!(again.comments, shown.writing.comments);
}

#[test]
fn what_another_device_wrote_is_taken_when_nothing_was_written_here() {
    let mut shown = Shown::new(MockGuide::First);
    let other = elsewhere(&shown, "du téléphone");
    shown.writing.read(other);
    assert_eq!(shown.writing.message, "du téléphone");
    assert_eq!(shown.writing.conflict(), None);
}

#[test]
fn two_versions_wait_for_the_human() {
    let conflict = || {
        let mut shown = Shown::new(MockGuide::First);
        elsewhere(&shown, "du téléphone");
        shown.writing.message = "du PC".into();
        save(&mut shown);
        assert_eq!(shown.writing.message, "du PC", "nothing is lost");
        assert_eq!(shown.writing.to_save(), None);
        shown
    };
    let mut shown = conflict();
    let [fr, en] = shown.both(|review| review.writing.conflict().unwrap());
    assert_eq!(fr.text, "Ta relecture a changé sur un autre appareil.");
    assert_eq!(en.keep, "Keep this one");
    shown.writing.take_other();
    assert_eq!(shown.writing.message, "du téléphone");
    assert_eq!(shown.writing.to_save(), None);

    let mut shown = conflict();
    shown.writing.keep_mine();
    save(&mut shown);
    assert_eq!(shown.writing.conflict(), None);
    let kept = shown.client.review_draft(&shown.task).unwrap();
    assert_eq!(kept.message, "du PC");
}

#[test]
fn a_draft_the_service_refuses_is_said_and_not_sent_again_all_by_itself() {
    let mut shown = Shown::new(MockGuide::First);
    shown.writing.message = "trop long".into();
    let draft = shown.writing.to_save().unwrap();
    let refusal = ClientError::Api {
        code: "invalid".into(),
        message: "Too long.".into(),
    };
    shown.writing.not_saved(draft, refusal);
    assert_eq!(shown.writing.to_save(), None);
    assert!(shown.writing.is_unfinished());
    let [fr, en] = shown.both(|review| review.writing.failure().unwrap());
    assert!(
        (fr.text).starts_with("Ta relecture n'est pas enregistrée. L"),
        "{}",
        fr.text
    );
    let why = en.text.strip_prefix("Your review is not saved. ").unwrap();
    assert!(why.starts_with(char::is_uppercase), "{why}");
    assert!(why.ends_with("invalid request."), "{why}");
    // Reading again does not help; the human does.
    let known = shown.client.review_draft(&shown.task).unwrap();
    shown.writing.read(known);
    assert_eq!(shown.writing.to_save(), None);
    shown.writing.save_again();
    assert!(shown.writing.to_save().is_some());

    let draft = shown.writing.to_save().unwrap();
    let refusal = ClientError::Api {
        code: "invalid".into(),
        message: "Too long.".into(),
    };
    shown.writing.not_saved(draft, refusal);
    shown.writing.message = "court".into();
    assert_eq!(shown.writing.failure(), None);
    save(&mut shown);
    assert!(!shown.writing.is_unfinished());
}

#[test]
fn a_draft_the_service_did_not_get_leaves_at_the_next_read() {
    let mut shown = Shown::new(MockGuide::First);
    shown.writing.message = "du PC".into();
    let draft = shown.writing.to_save().unwrap();
    let lost = ClientError::Unavailable("down".into());
    shown.writing.not_saved(draft, lost);
    assert!(shown.writing.failure().is_some());
    assert_eq!(shown.writing.to_save(), None, "not in a loop");
    let known = shown.client.review_draft(&shown.task).unwrap();
    shown.writing.read(known);
    assert_eq!(shown.writing.failure(), None);
    save(&mut shown);
    assert!(shown.writing.is_saved());
}

#[test]
fn a_review_only_looked_at_is_not_begun() {
    let mut shown = Shown::new(MockGuide::First);
    shown.writing = Writing::open(&shown.guide, ReviewDraft::default());
    assert!(!shown.writing.is_begun());
    shown.writing.message = "Autre chose".into();
    assert!(shown.writing.is_begun());
}

#[test]
fn an_answer_refused_for_the_draft_still_lets_the_human_keep_theirs() {
    let mut shown = Shown::new(MockGuide::Corrections);
    let mine = shown.writing.message.clone();
    elsewhere(&shown, "du téléphone");
    let decision = shown.review().decision(None);
    let sent = (shown.client).ask_corrections(&shown.task, &shown.request, None, &decision);
    shown.writing.refused(&sent.unwrap_err());
    // Nothing was written here, and the other version does not take the place of what was sent.
    let draft = shown.client.review_draft(&shown.task).unwrap();
    shown.writing.read(draft);
    assert_eq!(shown.writing.message, mine);
    assert!(shown.writing.conflict().is_some());
    shown.writing.keep_mine();
    let decision = shown.review().decision(None);
    let sent = (shown.client).ask_corrections(&shown.task, &shown.request, None, &decision);
    sent.unwrap();
}

#[test]
fn a_refused_note_goes_back_in_its_form() {
    let mut shown = Shown::new(MockGuide::First);
    shown.writing.type_note(12, "à refaire vite");
    let _ = shown.writing.redo(12, None);
    assert!(shown.writing.is_judging());
    shown.writing.judgement_refused(12);
    assert_eq!(shown.writing.note(12), Some("à refaire vite"));
    let review = shown.review();
    let request = review.request(12).unwrap();
    assert_eq!(review.state(request), RequestState::ToCheck);
}

#[test]
fn an_opinion_on_its_way_survives_a_read_of_the_review() {
    let mut shown = Shown::new(MockGuide::First);
    let _ = shown.writing.good(12, None);
    shown.read_again();
    let review = shown.review();
    let request = review.request(12).unwrap();
    assert_eq!(review.state(request), RequestState::Good);
}

#[test]
fn a_read_that_was_on_its_way_does_not_take_an_opinion_back() {
    let mut shown = Shown::new(MockGuide::First);
    let before = shown.guide.clone();
    shown.writing.asks();
    let judgement = shown.writing.good(12, None);
    { shown.client.judge_point(&shown.task, 12, &judgement) }.unwrap();
    shown.writing.judgement_in(12);
    shown.writing.settle(&before);
    let state = |shown: &Shown| {
        let review = shown.review();
        review.state(review.request(12).unwrap())
    };
    assert_eq!(state(&shown), RequestState::Good);
    // The next one was asked for after the answer: it is the one that is right.
    shown.writing.asks();
    shown.writing.settle(&before);
    assert_eq!(state(&shown), RequestState::ToCheck);
}

#[test]
fn another_review_starts_from_its_own_requests() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(16);
    shown.writing.panel = Some(Panel::Corrections);
    shown.writing.message = "gardé".into();
    let again = Shown::new(MockGuide::Again);
    let mut guide = again.guide.clone();
    guide.request = Some("req-next".into());
    shown.writing.settle(&guide);
    assert_eq!(shown.writing.selected, Some(Selected::Request(14)));
    assert_eq!(shown.writing.panel, None);
    assert_eq!(shown.writing.message, "gardé");
}

#[test]
fn what_was_written_without_the_guide_joins_the_draft() {
    let written = Shown::new(MockGuide::Corrections).writing.comments;
    let empty = ReviewComments::default();
    let of = |message: &str| {
        let shown = Shown::new(MockGuide::First);
        let mut draft = shown.client.review_draft(&shown.task).unwrap();
        draft.message = message.into();
        Writing::open(&shown.guide, draft)
    };
    let mut writing = of("");
    writing.join("ici", &written);
    assert_eq!(writing.message, "ici");
    assert_eq!(writing.comments, written);
    assert_eq!(writing.conflict(), None);
    assert!(writing.to_save().is_some(), "the service gets them");

    let mut writing = of("du téléphone");
    writing.join(" ", &empty);
    assert_eq!(writing.message, "du téléphone");
    assert!(writing.is_saved());
    writing.join("", &written);
    assert_eq!(writing.message, "du téléphone");
    assert_eq!(writing.comments, written);
    assert_eq!(writing.conflict(), None);

    // Two messages: none is thrown away before the human chose.
    let mut writing = of("du téléphone");
    writing.join("ici", &empty);
    assert_eq!(writing.message, "ici");
    assert!(writing.conflict().is_some());
    assert_eq!(writing.to_save(), None);
    let mut other = writing.clone();
    other.take_other();
    assert_eq!(other.message, "du téléphone");
    writing.keep_mine();
    assert_eq!(writing.to_save().unwrap().message, "ici");
}
