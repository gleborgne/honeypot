//! Where a point was written.

use std::collections::HashMap;

use honeypot_client::board::DocumentName;
use honeypot_client::places::{PlaceKind, TaskPlace};
use honeypot_core::{NoteSide, PlaceLines, PointPlace, Relocated};

use super::sample::*;
use crate::points::*;

fn at(place: &PointPlace, now: Option<Relocated>) -> [PlaceWords; 2] {
    let task = task(Vec::new());
    both(|| place_words(&task, place, now))
}

#[test]
fn a_line_of_code_follows_the_file() {
    let place = code(52, 52);
    let [fr, en] = at(&place, None);
    assert_eq!(
        [&*fr.text, &*en.text],
        ["menu.tsx, ligne 52", "menu.tsx, line 52"]
    );
    assert_eq!(fr.hint.unwrap(), "Ouvrir menu.tsx à la ligne 52");
    let here = PlaceLines { start: 61, end: 61 };
    let [fr, en] = at(&place, Some(Relocated::Moved(here)));
    assert_eq!(fr.text, "menu.tsx, ligne 61 (ligne 52 au départ)");
    assert_eq!(en.text, "menu.tsx, line 61 (line 52 at first)");
    let opens = PlaceTarget::Code {
        repo: None,
        path: "src/menu.tsx".into(),
        revision: Some("abc".into()),
        side: NoteSide::New,
        line: Some(61),
    };
    assert_eq!(fr.opens, Some(opens));
}

#[test]
fn a_lost_line_shows_its_first_words() {
    let [fr, en] = at(&code(48, 49), Some(Relocated::Lost));
    assert_eq!(
        [&*fr.text, &*en.text],
        ["menu.tsx, déplacé", "menu.tsx, moved"]
    );
    assert!(fr.lost);
    assert_eq!(fr.excerpt.as_deref(), Some("<nav class=\"menu\">"));
    assert_eq!(en.hint.as_deref(), Some("Open menu.tsx"));
    assert_eq!(both(at_first), ["Au départ", "At first"]);
}

#[test]
fn a_document_has_its_title_and_the_others_a_plain_word() {
    let mut place = PointPlace::Document {
        name: "audit".into(),
        version: 2,
        section: Some("Images".into()),
        excerpt: String::new(),
    };
    let mut task = task(Vec::new());
    // The task does not list it any more: its name is better than nothing.
    assert_eq!(place_words(&task, &place, None).excerpt, None);
    let texts = both(|| place_words(&task, &place, None).text);
    assert_eq!(texts, ["audit, « Images »", "audit, “Images”"]);
    task.document_names = vec![DocumentName {
        version: 1,
        execution: None,
        conclusion: String::new(),
        name: "audit".into(),
        title: "Audit du site".into(),
        published_at: None,
        report: None,
    }];
    if let PointPlace::Document { section, .. } = &mut place {
        *section = None;
    }
    assert_eq!(place_words(&task, &place, None).text, "Audit du site");

    let message = PointPlace::Message {
        entry: "e-4".into(),
        excerpt: "Je garde le menu".into(),
    };
    let [fr, _] = at(&message, None);
    assert_eq!(fr.text, "Un message de la conversation");
    assert!(matches!(fr.opens, Some(PlaceTarget::Message { entry }) if entry == "e-4"));
    let terminal = PointPlace::Terminal {
        excerpt: "error: 1".into(),
    };
    let [_, en] = at(&terminal, None);
    assert_eq!((&*en.text, en.opens, en.hint), ("Terminal", None, None));
}

#[test]
fn a_row_uses_the_place_the_screen_found() {
    let task = every_state();
    let here = PlaceLines { start: 50, end: 50 };
    let found = HashMap::from([(PointKey::Shared(15), Relocated::Moved(here))]);
    let sight = Sight {
        found: Some(&found),
        ..Sight::new(&task, noon())
    };
    let place = both(|| point_row(&sight, &task.points[4]).place.unwrap().text);
    assert_eq!(place[0], "menu.tsx, ligne 50 (ligne 48 au départ)");
}

#[test]
fn a_point_opens_the_file_of_its_own_repository() {
    let place = |id: &str, name: &str, path: &str| TaskPlace {
        id: id.into(),
        kind: PlaceKind::Worktree,
        name: name.into(),
        project: None,
        path: path.into(),
        git: None,
    };
    let places = [
        place("a", "Site / web", "C:\\work\\t1\\web"),
        place("b", "Site / api", "C:\\work\\t1\\api\\"),
    ];
    let found = |repo: Option<&str>| -> Vec<&str> {
        let folders = folders_of(&places, repo);
        folders.into_iter().map(|place| place.id.as_str()).collect()
    };
    assert_eq!(found(Some("api")), ["b"]);
    // Not said, or unknown: everywhere, as before.
    assert_eq!(found(None), ["a", "b"]);
    assert_eq!(found(Some("mobile")), ["a", "b"]);
}
