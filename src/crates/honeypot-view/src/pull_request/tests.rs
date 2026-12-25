use honeypot_client::board::BoardClient;
use honeypot_client::logbook::LogbookClient;
use honeypot_client::mock::MockClient;
use honeypot_core::TaskId;

use super::*;

const TASK: &str = "t-webhook";

fn known() -> Known {
    let client = MockClient::new();
    let task = TaskId::from(TASK);
    let tasks = client.board().unwrap();
    let row = tasks.iter().find(|t| t.id == task).unwrap();
    Known::of(row, &client.logbook(&task).unwrap())
}

fn sample() -> Known {
    let mut known = known();
    known.title = "Corriger le menu".into();
    known.now = Some("Le menu se ferme au clavier.".into());
    known.done = vec!["Échap ferme le menu.".into()];
    known.left = Vec::new();
    known.points = 5;
    let tests = known.tests.as_mut().unwrap();
    (tests.passed, tests.count, tests.changes_since) = (true, Some(214), 0);
    known
}

fn by_haiku() -> PullRequestText {
    PullRequestText {
        title: "Menu : fermeture au clavier".into(),
        body: "- La touche Échap ferme le menu.\n- Le focus revient.\n\n- [ ] Le tactile.\n".into(),
    }
}

#[test]
fn the_copied_text_has_the_words_of_the_logbook_and_the_checks() {
    assert_eq!(
        describe(&sample(), None, "fr").markdown(),
        "# Corriger le menu\n\nLe menu se ferme au clavier.\n\n\
         ## Ce qui change\n\n- Échap ferme le menu.\n\n\
         ## Vérification\n\n- 214 tests réussis, après la dernière modification.\n\
         - 5 points traités.\n"
    );
}

#[test]
fn the_words_of_the_concierge_take_the_place_of_the_logbook_not_of_the_checks() {
    let text = describe(&sample(), Some(&by_haiku()), "en");
    assert_eq!(text.title, "Menu : fermeture au clavier");
    let headings: Vec<_> = text.parts.iter().map(|p| p.heading.as_str()).collect();
    assert_eq!(headings, ["What changes", "Left to do", "Checks"]);
    assert_eq!(text.parts[1].lines, ["Le tactile."]);
    assert!(text.markdown().contains("214 tests passed"));
}

#[test]
fn a_test_is_named_only_when_it_passed_and_the_text_says_when_it_is_old() {
    let checks = |change: fn(&mut TestResult)| {
        let mut known = sample();
        known.points = 0;
        change(known.tests.as_mut().unwrap());
        let text = describe(&known, None, "fr");
        text.parts.into_iter().nth(1).map(|part| part.lines)
    };
    assert_eq!(checks(|t| t.passed = false), None);
    assert_eq!(checks(|t| t.count = None), None);
    let old = checks(|t| t.changes_since = 2).unwrap();
    assert_eq!(old, ["214 tests réussis, avant la dernière modification."]);
}

#[test]
fn neither_the_conversation_nor_what_was_asked_is_in_the_text() {
    let client = MockClient::new();
    let task = TaskId::from(TASK);
    let text = describe(&known(), None, "fr").markdown();
    for entry in client.logbook(&task).unwrap().entries {
        let said = entry.last_words.map(|said| said.text);
        assert!(said.is_none_or(|said| !text.contains(&said)));
    }
}

#[test]
fn an_answer_after_the_copy_changes_nothing() {
    let mut draft = Draft::default();
    let asked = draft.ask("fr", false);
    draft.copy();
    draft.answer(&asked, Some(by_haiku()));
    assert_eq!((draft.author, draft.written.clone()), (Author::Kept, None));

    // The person asks again: only the last question counts.
    let first = draft.ask("fr", false);
    let second = draft.ask("fr", false);
    draft.answer(&first, None);
    assert_eq!(draft.author, Author::Writing);
    draft.answer(&second, Some(by_haiku()));
    assert_eq!(draft.author, Author::Concierge);
    draft.copy();
    assert_eq!(draft.author, Author::Concierge);
}

#[test]
fn a_text_of_the_concierge_stays_until_it_wrote_another_one() {
    let _here = use_locale_here("en");
    let known = sample();
    let mut draft = Draft::default();
    let first = draft.ask("fr", false);
    draft.answer(&first, None);
    assert_eq!(draft.author_words(), tr("ui.pr.failed"));
    let retried = draft.retry();
    assert_eq!((retried.language.as_str(), retried.again), ("fr", false));
    draft.answer(&retried, Some(by_haiku()));
    let shown = draft.describe(&known, "fr");
    assert_eq!(shown.title, "Menu : fermeture au clavier");

    // Written again in the other language: the first text stays, whole in its own.
    let second = draft.ask("en", true);
    assert_eq!(draft.describe(&known, "en"), shown);
    draft.answer(&second, None);
    assert_eq!(draft.describe(&known, "en"), shown);
    assert_eq!(draft.author_words(), tr("ui.pr.failed_again"));
    let retried = draft.retry();
    assert!(retried.again && retried.number > second.number);
    // Copied meanwhile: it is still a text of the concierge.
    draft.copy();
    assert_eq!(draft.author, Author::Concierge);
    draft.answer(&retried, None);
    assert_eq!(draft.author, Author::Concierge);

    let last = draft.ask("en", true);
    draft.answer(&last, Some(by_haiku()));
    assert_eq!(
        draft.describe(&known, "en").parts[0].heading,
        "What changes"
    );
}

#[test]
fn the_language_is_the_one_chosen_for_the_project_else_that_of_the_app() {
    let _here = use_locale_here("fr");
    assert_eq!(language(Some("en".into())), "en");
    assert_eq!(language(Some("xx".into())), "fr");
    assert_eq!(language(None), "fr");
    assert_eq!(languages().len(), supported_locales().len());
}
