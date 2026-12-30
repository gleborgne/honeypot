//! "What happened?", in each of its states.

use honeypot_client::{ClientError, WhatHappened};
use jiff::Timestamp;

use super::super::*;
use super::sample::{One, ago, both};

fn happened(one: &One, lines: &[String], left_out: u32) -> WhatHappened {
    WhatHappened {
        since: ago(90),
        lines: lines.to_vec(),
        tasks: vec![one.task.id.clone()],
        left_out: left_out as _,
    }
}

fn of(one: &One, asked: &Asked) -> [Option<Told>; 2] {
    one.both(|_, scene| told(asked, scene))
}

fn text(one: &One, lines: &[String], left_out: u32) -> [String; 2] {
    let asked = Asked::Told(happened(one, lines, left_out), one.now);
    of(one, &asked).map(|told| told.unwrap().text)
}

#[test]
fn the_text_links_its_tasks_and_counts_the_others() {
    let mut one = One::running();
    one.task.title = "The [new] menu".into();
    let lines = [
        "“The [new] menu” waits.".to_owned(),
        " ".into(),
        "2 * 3.".into(),
    ];
    let [fr, en] = text(&one, &lines, 2);
    let id = &one.task.id;
    let link = format!("“[The \\[new\\] menu](task:honeypot/{id})” waits.");
    let parts: Vec<_> = fr.split("\n\n").collect();
    assert_eq!(parts[..2], [link.as_str(), "2 \\* 3."]);
    assert_eq!(
        parts[2],
        "Il s'est aussi passé quelque chose dans 2 autres tâches."
    );
    assert!(en.ends_with("2 other tasks."), "{en}");
    // A task it does not tell about is not linked.
    let mut other = happened(&one, &lines, 0);
    other.tasks.clear();
    let [fr, _] = of(&one, &Asked::Told(other, one.now));
    assert!(!fr.unwrap().text.contains("task:"));
}

#[test]
fn nothing_new_is_said_too() {
    let one = One::running();
    let [fr, en] = text(&one, &[], 0);
    assert!(fr.ends_with('.') && fr != en);
    let [fr, _] = text(&one, &[], 1);
    assert_eq!(fr, "Il s'est passé quelque chose dans 1 tâche.");
}

#[test]
fn it_says_when_it_was_written_and_what_moved_since() {
    let one = One::running();
    let at = |at: Timestamp| {
        let asked = Asked::Told(happened(&one, &["Done.".into()], 0), at);
        of(&one, &asked).map(Option::unwrap)
    };
    let [fr, en] = at(ago(20));
    assert_eq!(fr.state, ToldState::Told);
    assert_eq!(
        fr.changed.as_deref(),
        Some("Il s'est passé autre chose depuis.")
    );
    assert!(en.changed.is_some() && fr.again.is_some());
    let [when, _] = both(|| at_words(ago(20), one.now));
    assert!(fr.author.unwrap().contains(&when));
    assert_eq!(at(one.now)[0].changed, None);
}

#[test]
fn asking_again_keeps_the_text_before() {
    let one = One::running();
    let [fr, _] = of(&one, &Asked::Asking { before: None });
    let first = fr.unwrap();
    assert_eq!(
        (first.text.as_str(), first.again),
        ("Le concierge écrit…", None)
    );
    let before = Some((happened(&one, &["Done.".into()], 0), ago(20)));
    let [fr, en] = of(&one, &Asked::Asking { before });
    let again = fr.unwrap();
    assert_eq!(
        (again.state, again.text.as_str()),
        (ToldState::Asking, "Done.")
    );
    assert_eq!((again.again, again.changed), (None, None));
    assert_eq!(en.unwrap().state, ToldState::Asking);
}

#[test]
fn a_refusal_says_why_and_a_concierge_turned_off_says_nothing() {
    let one = One::running();
    let refused = |why: &str| {
        of(
            &one,
            &Asked::Refused(ClientError::ConciergeUnavailable(why.into())),
        )
    };
    assert_eq!(refused("off"), [None, None]);
    assert_eq!(refused("no_agent"), [None, None]);
    let [fr, en] = refused("budget").map(Option::unwrap);
    assert_eq!(fr.state, ToldState::Unavailable);
    assert!(fr.text.ends_with('.') && fr.text != en.text, "{}", fr.text);
    assert!(fr.again.is_some());
    assert_eq!(fr.author, None);
}
