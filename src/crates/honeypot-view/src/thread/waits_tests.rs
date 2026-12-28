//! The one list of what waits: a question of a document and of the conversation is one object.

use honeypot_core::ExecutionStatus;
use honeypot_core::event::HumanRequestKind;
use honeypot_core::projection::WaitReason;

use super::sample::{Open, answer, asked, document, of_plan};
use super::waits::asks_the_same;
use super::*;
use crate::board::Mood;
use crate::board::tests::sample::{ago, both, question, waits as waiting};

/// `prompts`: asked in the conversation, one inbox line each.
fn list(open: &mut Open, prompts: &[&str]) -> [Waits; 2] {
    let mut talk = HomeTalk {
        asks: Vec::new(),
        elsewhere: Vec::new(),
        said: Vec::new(),
    };
    for prompt in prompts {
        let one = std::mem::replace(&mut open.one, crate::board::tests::sample::One::running());
        open.one = one.asks(question(prompt));
        let request = open.one.inbox.last().unwrap().id.clone();
        talk.asks.push(Block::Ask {
            id: request.to_string(),
            request,
            ask: Some(HumanRequestKind::AskHuman),
            prompt: (*prompt).to_owned(),
            options: Vec::new(),
            from: None,
            held: None,
        });
    }
    open.both(|page| waits(page, &talk))
}

fn with_question(mut open: Open, given: Option<serde_json::Value>) -> Open {
    open.documents = vec![document("plan", "Menu plan", 2)];
    open.questions = vec![of_plan(asked(given))];
    open
}

fn cards(waits: &Waits) -> Vec<&crate::documents::QuestionCard> {
    let list = waits.list.iter();
    list.filter_map(|wait| match wait {
        Wait::Question(card) => Some(card),
        Wait::Card(_) => None,
    })
    .collect()
}

#[test]
fn a_question_of_a_document_alone_holds_nothing() {
    let [fr, en] = list(&mut with_question(Open::running(), None), &[]);
    assert_eq!(fr.title.as_deref(), Some("1 à décider"));
    assert_eq!(en.title.as_deref(), Some("1 to decide"));
    assert_eq!(fr.note.as_deref(), Some("ne bloque pas le travail"));
    let card = cards(&fr)[0];
    assert_ne!(card.head.mood, Mood::Yours);
    assert_eq!(card.asked, "Demandé par Dev, dans Menu plan, version 2");
    assert_eq!(card.request, None);
}

#[test]
fn the_same_question_in_both_places_is_answered_once() {
    let mut open = with_question(Open::running(), None);
    open.one.glance().agents = vec![waiting("dev", "Dev", WaitReason::Human)];
    let [fr, _] = list(
        &mut open,
        &["keep the old menu\nIt weighs 40 KB.", "Which icons?"],
    );
    assert_eq!(fr.list.len(), 2, "{:?}", fr.list);
    let card = cards(&fr)[0];
    assert_eq!(card.request.as_ref(), Some(&open.one.inbox[0].id));
    // Nothing goes on without it: amber, and the note does not say the contrary.
    assert_eq!(card.head.mood, Mood::Yours);
    assert_eq!(fr.note, None);
}

#[test]
fn only_the_question_of_an_agent_takes_the_answer_of_a_document() {
    use HumanRequestKind as K;
    let same = |ask| {
        asks_the_same(
            ask,
            "Keep the old menu?\nIt weighs 40 KB.",
            "keep the old menu",
        )
    };
    assert!(same(Some(K::AskHuman)) && same(Some(K::AskParent)));
    // Any words given to a gate let the work go on.
    for ask in [K::Review, K::Question, K::LoopMax, K::StepFailure] {
        assert!(!same(Some(ask)), "{ask:?}");
    }
    assert!(!same(None), "a permission");
}

/// The engine asks it as a question of the agent: any words would choose a version of the file.
#[test]
fn a_document_never_answers_for_the_versions_of_a_file() {
    for locale in honeypot_i18n::supported_locales() {
        let file = [("path", "src/menu.rs".to_owned())];
        let prompt = honeypot_i18n::translate_in(&locale, "engine.human.versions", &file);
        let ask = Some(HumanRequestKind::AskHuman);
        assert!(!asks_the_same(ask, &prompt, &prompt), "{prompt}");
    }
}

#[test]
fn a_gate_that_asks_the_words_of_a_document_keeps_its_own_card() {
    let open = with_question(Open::running(), None);
    let mut talk = HomeTalk::default();
    talk.asks.push(Block::Ask {
        id: "review".into(),
        request: "review".into(),
        ask: Some(HumanRequestKind::Review),
        prompt: "Keep the old menu?".into(),
        options: Vec::new(),
        from: None,
        held: None,
    });
    let [fr, _] = open.both(|page| waits(page, &talk));
    assert_eq!(fr.list.len(), 2, "{:?}", fr.list);
    assert_eq!(cards(&fr)[0].request, None);
}

#[test]
fn an_answer_stays_while_it_can_change() {
    let mut open = with_question(Open::running(), Some(answer("waiting", true)));
    let [fr, en] = list(&mut open, &[]);
    assert_eq!(fr.title, None);
    let of = |waits: &Waits| cards(waits)[0].answered.clone().unwrap();
    let when = super::sample::at(10);
    assert_eq!(of(&fr).text, format!("Tu as répondu « No », {when}."));
    assert_eq!(of(&fr).change.as_deref(), Some("Changer"));
    assert_eq!(of(&en).change.as_deref(), Some("Change"));
    assert!(of(&fr).note.unwrap().starts_with("Dev la lira"));
    // Read by the agent: it is in the document and in the logbook, no more here.
    let mut open = with_question(Open::running(), Some(answer("delivered", false)));
    assert_eq!(list(&mut open, &[])[0], Waits::default());
    // Taken back: it waits again.
    let mut open = with_question(Open::running(), Some(answer("removed", true)));
    assert!(cards(&list(&mut open, &[])[0])[0].is_open());
}

#[test]
fn what_is_open_comes_before_what_was_answered() {
    let mut open = with_question(
        Open::idle(ExecutionStatus::WaitingAnswer),
        Some(answer("waiting", true)),
    );
    let [fr, _] = list(&mut open, &["Which icons?"]);
    assert!(matches!(
        fr.list[0],
        Wait::Card(WaitingCard::Ask { held: true, .. })
    ));
    assert!(matches!(fr.list[1], Wait::Question(_)));
}

#[test]
fn nobody_answers_while_honeypot_is_cut() {
    let mut open = with_question(Open::running(), Some(answer("waiting", true)));
    open.cut = Some(ago(1));
    let [fr, _] = list(&mut open, &[]);
    let card = cards(&fr)[0];
    assert!(card.refused.is_some());
    assert_eq!(card.answered.as_ref().unwrap().change, None);
}

#[test]
fn nothing_that_waits_is_an_empty_list() {
    assert_eq!(list(&mut Open::running(), &[]), both(Waits::default));
}

#[test]
fn the_questions_of_a_document_are_one_line() {
    let mut open = with_question(Open::running(), None);
    let mut second = open.questions[0].clone();
    second.asked.question.id = "other".into();
    second.asked.question.text = "Which icons?".into();
    open.questions.push(second);
    let [mut fr, mut en] = list(&mut open, &["Which name?"]);
    assert_eq!(fr.title.as_deref(), Some("3 à décider"));
    let here = honeypot_i18n::use_locale_here("fr");
    let lines = fr.take_documents();
    drop(here);
    let _here = honeypot_i18n::use_locale_here("en");
    let english = en.take_documents();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, "2 décisions sur Menu plan");
    assert_eq!(english[0].text, "2 decisions on Menu plan");
    assert!(!lines[0].held);
    // What is asked in the conversation stays on the page.
    assert!(matches!(fr.list[..], [Wait::Card(_)]));
}

#[test]
fn a_document_with_only_answers_takes_no_line() {
    let mut open = with_question(Open::running(), Some(answer("waiting", true)));
    let [mut fr, _] = list(&mut open, &[]);
    assert!(fr.take_documents().is_empty() && fr.list.is_empty());
}

#[test]
fn a_question_answered_in_the_conversation_waits_no_more() {
    let mut open = with_question(Open::running(), None);
    for asked in &mut open.questions {
        asked.asked.talk = serde_json::from_value(serde_json::json!({
            "at": "2026-12-27T09:00:00Z", "with": { "by": "concierge" }
        }))
        .unwrap();
    }
    for waits in list(&mut open, &[]) {
        assert!(cards(&waits).is_empty());
    }
}
