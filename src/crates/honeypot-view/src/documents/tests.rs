//! The comparison of two versions, the top of a document, its questions.

use honeypot_client::board::{DocumentDetail, DocumentItem, DocumentTracking};
use honeypot_client::results::DocumentVersion;
use honeypot_core::DocumentKind;
use serde_json::json;

use super::*;
use crate::board::tests::sample::{ago, both, noon};
use crate::thread::sample::{answer, asked, at, dev, document, human};

const OLD: &str = "# Plan\n\nThe menu opens fast.\n\n## Steps\n\n1. Draw the menu with old icons\n\
                   2. Read it aloud\n\nThe end.";
const NEW: &str = "# Plan\n\nThe menu opens fast.\n\n## Steps\n\n1. Draw the menu with new icons\n\
                   3. Something else entirely\n\nThe end.";

fn side(words: &[WordPiece], dropped: WordChange) -> String {
    let kept = words.iter().filter(|w| w.change != dropped);
    kept.map(|w| w.text.as_str()).collect()
}

#[test]
fn a_changed_passage_says_its_words_and_nothing_is_lost() {
    let [fr, en] = both(|| compare(OLD, NEW));
    assert_eq!(fr.changes, 3);
    assert_eq!(fr.count, "1 passage changé, 1 ajouté, 1 retiré");
    assert_eq!(en.count, "1 passage changed, 1 added, 1 removed");
    let changed = fr.parts.iter().find_map(|part| match part {
        ComparedPart::Changed {
            words,
            before,
            after,
        } => Some((words, before, after)),
        _ => None,
    });
    let (words, before, after) = changed.expect("a changed passage");
    assert_eq!(&side(words, WordChange::Added), before);
    assert_eq!(&side(words, WordChange::Removed), after);
    let gone = words.iter().find(|w| w.change == WordChange::Removed);
    assert_eq!(gone.unwrap().text, "old");
    // The title above says where the reader is; the rest is folded.
    assert!(fr.parts.contains(&ComparedPart::Heading("## Steps".into())));
    let ComparedPart::Same { label, text } = &fr.parts[0] else {
        panic!("{:?}", fr.parts);
    };
    assert_eq!(label, "2 parties sans changement");
    assert_eq!(text, "# Plan\n\nThe menu opens fast.");
}

#[test]
fn other_line_ends_are_no_change_and_code_is_kept_as_it_is() {
    let [fr, en] = both(|| compare("One\ntwo  three\n\n\nFour", "One two\nthree\n\nFour"));
    assert_eq!((fr.changes, fr.count.as_str()), (0, "Rien n'a changé"));
    assert_eq!(en.count, "Nothing changed");
    assert_eq!(fr.parts.len(), 1);
    let code = compare("```\na\n\nb\n```", "```\na\n\n  b\n```");
    assert_eq!(code.changes, 1);
    assert_eq!(compare("", "").parts, []);
    assert!(matches!(&compare("", "New")
        .parts[..], [ComparedPart::Added(text)] if text == "New"));
    assert!(matches!(
        &compare("Old", "").parts[..],
        [ComparedPart::Removed(_)]
    ));
}

// ------------------------------------------------------------ the top of a document

/// The version 3 of a plan, read at the version 2.
fn plan() -> DocumentDetail {
    let mut summary = document("plan", "Menu plan", 3);
    summary.read_version = Some(2);
    DocumentDetail {
        summary,
        shown_version: 3,
        text: NEW.into(),
        items: Vec::new(),
        questions: Vec::new(),
        tracking: None,
    }
}

fn versions() -> Vec<DocumentVersion> {
    let version = |version, minutes, by| DocumentVersion {
        version,
        at: ago(minutes),
        by,
        kind: DocumentKind::Plan,
        title: "Menu plan".into(),
        summary: String::new(),
        execution: None,
        step: None,
        code: None,
    };
    vec![version(3, 30, dev()), version(2, 50, human())]
}

fn item(id: &str) -> DocumentItem {
    serde_json::from_value(json!({ "id": id, "title": id, "status": "todo", "updated_at": ago(9) }))
        .expect("an item")
}

#[test]
fn a_document_says_its_version_and_whether_the_code_moved() {
    let of = |stale| both(|| header(&plan(), &versions(), stale, false, noon()));
    let [fr, en] = of(Some(3));
    assert_eq!(fr.version, "Version 3");
    assert_eq!(fr.signed, format!("Dev, {}", at(30)));
    assert_eq!(fr.stale.as_deref(), Some("Le code a changé 3 fois depuis"));
    assert_eq!(
        (fr.edit.as_deref(), en.edit.as_deref()),
        (Some("Modifier"), Some("Edit"))
    );
    assert_eq!(fr.old, None);
    assert!(fr.kind.is_some());
    for nothing in [None, Some(0)] {
        assert_eq!(of(nothing)[0].stale, None);
    }
    assert_eq!(header(&plan(), &[], None, true, noon()).edit, None);
}

#[test]
fn an_old_version_cannot_be_edited_and_leads_to_the_last() {
    let mut old = plan();
    old.shown_version = 2;
    let [fr, en] = both(|| header(&old, &versions(), Some(3), false, noon()));
    assert_eq!((fr.edit, fr.stale), (None, None));
    let link = fr.old.unwrap();
    assert_eq!(link.text, "Tu lis une ancienne version.");
    assert_eq!((link.go.as_str(), link.newest), ("Aller à la version 3", 3));
    assert_eq!(en.old.unwrap().go, "Go to version 3");
    // Its author is not the one of the last version.
    let unknown = header(&old, &[], None, false, noon());
    assert_eq!(unknown.signed, "");
    // Nothing "since your last reading" there.
    let compared = compare(OLD, NEW);
    assert_eq!(top_box(&old, Some(&compared), None, false, noon()), None);
}

#[test]
fn the_versions_say_which_one_was_read() {
    let [fr, en] = both(|| version_lines(&versions(), &plan(), noon()));
    assert!(fr[0].shown && !fr[1].shown);
    assert!(
        fr[1].detail.ends_with(", ta dernière lecture"),
        "{}",
        fr[1].detail
    );
    assert!(en[1].detail.ends_with(", your last reading"));
    assert!(!fr[0].detail.contains("lecture"));
}

#[test]
fn the_top_box_has_only_what_there_is() {
    let mut detail = plan();
    let top = |detail: &DocumentDetail, since: Option<&Compared>, explained: Option<&str>| {
        both(|| top_box(detail, since, explained, false, noon()))
    };
    assert_eq!(top(&detail, None, None), [None, None]);
    let same = compare(OLD, OLD);
    assert_eq!(top(&detail, Some(&same), None), [None, None]);
    // Since the last reading: what changed is counted when the concierge says nothing.
    let changed = both(|| compare(OLD, NEW));
    let since = top(&detail, Some(&changed[0]), Some(" "))[0]
        .clone()
        .unwrap();
    assert_eq!((since.essential, since.decide), (None, None));
    let since = since.since.unwrap();
    assert_eq!(since.title, "Depuis ta dernière lecture");
    assert_eq!(since.text, "1 passage changé, 1 ajouté, 1 retiré.");
    assert_eq!(since.see, "Voir les 3 changements");
    assert_eq!(
        (since.from.as_str(), since.version),
        ("depuis la version 2", 2)
    );
    let said = top(&detail, Some(&changed[1]), Some("The icons changed."))[1].clone();
    assert_eq!(said.unwrap().since.unwrap().text, "The icons changed.");
    // Never read, or read already: no such line.
    for read in [None, Some(3)] {
        detail.summary.read_version = read;
        assert_eq!(top(&detail, Some(&changed[0]), None)[0], None);
    }
    detail.summary.summary = "4 steps.".into();
    let essential = top(&detail, None, None)[0].clone().unwrap().essential;
    assert_eq!(essential, Some(("L'essentiel".into(), "4 steps.".into())));
}

#[test]
fn what_is_left_to_decide_is_counted_the_open_ones_first() {
    let mut detail = plan();
    detail.questions = vec![asked(Some(answer("waiting", true))), asked(None)];
    let decide = |detail: &DocumentDetail| {
        both(|| {
            top_box(detail, None, None, false, noon())
                .unwrap()
                .decide
                .unwrap()
        })
    };
    let [fr, en] = decide(&detail);
    assert_eq!(
        (fr.title.as_str(), en.title.as_str()),
        ("À décider", "To decide")
    );
    assert_eq!(fr.left.as_deref(), Some("reste 1 sur 2"));
    assert!(fr.cards[0].is_open() && !fr.cards[1].is_open());
    detail.questions.truncate(1);
    let [fr, _] = decide(&detail);
    assert_eq!((fr.title.as_str(), fr.left), ("Répondu", None));
}

#[test]
fn a_question_says_who_asks_and_what_is_recommended() {
    let card = |answer, by: &honeypot_client::board::Author, cut| {
        let asked = asked(answer);
        both(|| question_card(("plan", "Menu plan"), &asked, Some(by), cut, noon()))
    };
    let [fr, en] = card(None, &dev(), false);
    assert_eq!(fr.asked, "Demandé par Dev, dans Menu plan, version 2");
    assert_eq!(en.asked, "Asked by Dev, in Menu plan, version 2");
    assert_eq!(fr.choices[0].recommended.as_deref(), Some("conseillé"));
    assert_eq!(fr.choices[1].recommended, None);
    assert_eq!(fr.refused, None);
    // Nobody asks themselves.
    assert_eq!(
        card(None, &human(), true)[0].asked,
        "Demandé dans Menu plan, version 2"
    );
    assert!(card(None, &human(), true)[0].refused.is_some());
    let note = |state| {
        card(Some(answer(state, true)), &dev(), false)[0]
            .answered
            .clone()
    };
    assert!(note("kept").unwrap().note.unwrap().starts_with("Gardée"));
    assert_eq!(
        note("delivered").unwrap().note.as_deref(),
        Some("Dev l'a lue.")
    );
    assert_eq!(note("removed"), None);
    let mut own = answer("waiting", true);
    own["text"] = json!("Read each part first.");
    let own = card(Some(own), &dev(), false)[0].answered.clone().unwrap();
    assert!(
        own.text.contains("« No. Read each part first. »"),
        "{}",
        own.text
    );
}

#[test]
fn a_comparison_names_the_version_read_and_who_explains() {
    let of = |with, explained| both(|| comparing(&plan(), with, &compare(OLD, NEW), explained));
    let [fr, en] = of(2, Some("The icons changed."));
    assert_eq!(fr.text, "comparée à la version 2, ta dernière lecture");
    assert_eq!(
        fr.detail,
        "Écrit par le concierge. 1 passage changé, 1 ajouté, 1 retiré."
    );
    assert_eq!(en.text, "compared with version 2, your last reading");
    let [fr, _] = of(1, None);
    assert_eq!(fr.text, "comparée à la version 1");
    assert_eq!(fr.detail, "1 passage changé, 1 ajouté, 1 retiré.");
    assert_eq!(fr.explained, None);
}

#[test]
fn an_old_version_shows_its_items_then_or_today() {
    let mut detail = plan();
    detail.items = vec![item("P1")];
    assert_eq!(tracking_choices(&detail), None);
    detail.shown_version = 2;
    detail.tracking = Some(DocumentTracking {
        counts: Default::default(),
        items: vec![item("P1"), item("P2")],
    });
    let [fr, en] = both(|| tracking_choices(&detail).unwrap().map(|(_, label)| label));
    assert_eq!(fr, ["Tel que publié", "Suivi actuel"]);
    assert_ne!(fr, en);
    assert_eq!(tracked_items(&detail, Tracking::AsPublished).len(), 1);
    assert_eq!(tracked_items(&detail, Tracking::Today).len(), 2);
    detail.shown_version = 3;
    assert_eq!(tracked_items(&detail, Tracking::AsPublished).len(), 2);
}

#[test]
fn a_document_written_anew_is_compared_at_once() {
    let text = |side: &str| -> String { (0..5000).map(|n| format!("{side}{n}\n\n")).collect() };
    let (old, new) = (text("old"), text("new"));
    let started = std::time::Instant::now();
    let changes = compare(&old, &new);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    assert!(changes.changes >= 5000);
}
