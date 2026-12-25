//! What the links of a document open, and the gestures on a passage.

use honeypot_client::results::{Made, Reacted, ReactionKind};

use super::*;
use crate::board::tests::sample::both;
use crate::thread::sample::{dev, human};

fn file(path: &str, line: Option<u32>) -> Option<Target> {
    Some(Target::File {
        path: path.into(),
        line,
    })
}

fn point(document: &str, id: &str) -> Option<Target> {
    Some(Target::Item {
        document: document.into(),
        id: id.into(),
    })
}

/// What `code` opens once linked; `None` when it stays plain code.
fn opens(code: &str) -> Option<Target> {
    let text = format!("See `{code}` there.");
    let linked = link_passages(&text, "audit", &["F2"], &["plan", "audit"]).into_owned();
    let url = linked.split_once("](")?.1.split_once(')')?.0.to_owned();
    target(&url, &["plan", "audit"])
}

#[test]
fn what_a_text_names_is_opened() {
    assert_eq!(opens("menu.tsx:48"), file("menu.tsx", Some(48)));
    assert_eq!(opens("src/menu.tsx"), file("src/menu.tsx", None));
    assert_eq!(opens("src\\menu.tsx:48:5"), file("src/menu.tsx", Some(48)));
    assert_eq!(opens("F2"), point("audit", "F2"));
    assert_eq!(opens("plan#P2"), point("plan", "P2"));
    assert_eq!(opens("plan"), Some(Target::Document("plan".into())));
    let test = Target::Test {
        path: "tests/menu.rs".into(),
        name: "keeps_the_focus".into(),
    };
    assert_eq!(opens("tests/menu.rs::keeps_the_focus"), Some(test));
    for plain in [
        "list.len",
        "F9",
        "cargo test",
        "npm:react",
        "../secret.txt",
        "a::b",
    ] {
        assert_eq!(opens(plain), None, "{plain}");
    }
}

#[test]
fn a_link_of_an_agent_opens_nothing_outside_the_task() {
    let of = |url: &str| target(url, &["plan"]);
    assert_eq!(
        of("https://a.b/c"),
        Some(Target::Web("https://a.b/c".into()))
    );
    assert_eq!(
        of("shots/menu.png"),
        Some(Target::Image("shots/menu.png".into()))
    );
    assert_eq!(of("./src/a.rs#L12"), file("src/a.rs", Some(12)));
    assert_eq!(of("plan#P1"), point("plan", "P1"));
    for unsafe_url in [
        "javascript:alert(1)",
        "file:///C:/Windows/a.txt",
        "C:/Windows/a.txt",
        "/etc/hosts.txt",
        "../../a.png",
        "hp-file:../../a.txt",
        "hp-test:/a.rs::b",
        "",
    ] {
        assert_eq!(of(unsafe_url), None, "{unsafe_url}");
    }
}

#[test]
fn a_target_says_what_a_click_does() {
    let of = |url: &str| both(|| target(url, &["plan"]).unwrap().hint());
    assert_eq!(
        of("src/menu.tsx:48"),
        ["Ouvrir menu.tsx à la ligne 48", "Open menu.tsx at line 48"]
    );
    assert_eq!(of("plan#P2")[0], "Voir le point P2");
    for url in ["src/a.rs", "tests/a.rs::b", "plan", "a.png", "https://a.b"] {
        let [fr, en] = of(url);
        assert!(!fr.contains("ui.") && fr != en, "{url}: {fr}");
    }
}

#[test]
fn a_passage_has_four_gestures_and_nobody_is_asked_without_an_agent() {
    let of = |author: &honeypot_client::board::Author, agents| both(|| gestures(author, agents));
    let [fr, en] = of(&dev(), true);
    let labels: Vec<_> = fr.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Noter pour moi",
            "Demander une précision",
            "Ajouter à ma relecture",
            "Suivre comme point"
        ]
    );
    assert_eq!(fr[1].detail, "Part tout de suite à Dev");
    assert!(
        fr.iter()
            .zip(&en)
            .all(|(a, b)| a.label != b.label && a.detail != b.detail)
    );
    let mut gone = dev();
    gone.live = false;
    assert_eq!(
        of(&gone, true)[0][1].detail,
        "Dev la lira à son prochain tour"
    );
    assert_eq!(
        of(&human(), true)[0][1].detail,
        "Part à l'agent de la tâche"
    );
    let kinds: Vec<_> = of(&human(), false)[0].iter().map(|g| g.kind).collect();
    assert_eq!(
        kinds,
        [
            ReactionKind::Note,
            ReactionKind::Review,
            ReactionKind::Point
        ]
    );
    let [form, _] = both(|| gesture_form(ReactionKind::Ask, &dev()));
    assert_eq!(form.title, "Demander une précision à Dev");
    assert_eq!(form.send, "Envoyer à Dev");
    let [form, _] = both(|| gesture_form(ReactionKind::Note, &dev()));
    assert_eq!(
        (form.title.as_str(), form.send.as_str()),
        ("Noter pour moi", "Ajouter")
    );
}

#[test]
fn a_gesture_is_sent_only_when_it_says_something() {
    let of = |kind, quote: &str, text: &str| both(|| reaction(kind, 2, quote, text));
    let sent = of(ReactionKind::Note, "The menu", "  ")[0].clone().unwrap();
    assert_eq!((sent.version, sent.text), (2, None));
    let [fr, en] = of(ReactionKind::Ask, "The menu", " ");
    assert_eq!(fr, Err("Écris ta question.".into()));
    assert_ne!(fr, en);
    assert_eq!(
        of(ReactionKind::Point, " ", "x")[0],
        Err("Sélectionne d'abord un passage.".into())
    );
    assert!(of(ReactionKind::Ask, "a", &"x".repeat(4_001))[0].is_err());
    let long = of(ReactionKind::Note, &"é".repeat(3_000), "")[0]
        .clone()
        .unwrap();
    assert!(long.quote.chars().count() <= 2_000);
}

#[test]
fn a_gesture_done_says_where_it_went_and_what_undo_removes() {
    let made = Made::Note { id: "n1".into() };
    let reacted = |can_undo| Reacted {
        made: made.clone(),
        can_undo,
        number: Some(14),
        to: Some(dev()),
    };
    let of = |kind, can_undo| both(|| confirmed(kind, &reacted(can_undo)));
    let [fr, en] = of(ReactionKind::Note, true);
    assert_eq!(fr.text, "Note gardée dans « Notes » de la tâche");
    assert_eq!(
        (fr.undo.as_deref(), en.undo.as_deref()),
        (Some("Annuler"), Some("Undo"))
    );
    assert_eq!(
        (fr.undone.as_str(), fr.place),
        ("Note supprimée", See::Notes)
    );
    let [fr, _] = of(ReactionKind::Ask, false);
    assert_eq!(
        (fr.text.as_str(), fr.undo),
        ("Question envoyée à Dev", None)
    );
    assert_eq!(fr.place, See::Conversation);
    assert_eq!(
        of(ReactionKind::Point, true)[0].text,
        "Suivi : c'est le point 14"
    );
    assert_eq!(of(ReactionKind::Review, true)[0].place, See::Review);
    assert_eq!(fr.made, made);
}
