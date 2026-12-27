//! Where a task stands, and the report of a run.

use honeypot_client::TaskResult;
use honeypot_core::{Actor, ExecutionStatus};
use serde_json::{Value, json};

use super::sample::{Open, at, batch, dev, document, stands};
use super::*;
use crate::board::tests::sample::{action, ago, both, files, noon, passed, said};
use honeypot_core::projection::Activity;

fn texts(facts: &[BatchFact]) -> Vec<&str> {
    facts.iter().map(|f| f.text.as_str()).collect()
}

#[test]
fn where_it_stands_falls_back_from_the_note_to_the_words() {
    let mut open = Open::running();
    assert_eq!(open.on(standing), None);
    // The last words of a batch, when the task keeps none.
    let mut entry = batch(1, "Do it", 60, 40);
    entry.last_words = Some(said("I start.", 40));
    open = open.batches([entry]);
    let [fr, en] = open.both(|page| standing(page).unwrap());
    assert_eq!(fr.text, StandingText::Quote("« I start. »".into()));
    assert_eq!(en.text, StandingText::Quote("“I start.”".into()));
    open.one.glance().said = Some(said("It works.", 20));
    let fr = open.both(|page| standing(page).unwrap())[0].clone();
    assert_eq!(fr.text, StandingText::Quote("« It works. »".into()));
    assert_eq!(fr.when, Some(at(20)));
    assert!(fr.author.unwrap().contains("Dev"));
    // A fact says more than words.
    open.one.glance().tests = Some(passed(12, 15));
    open.one.glance().files = Some(files(3, true));
    let [fr, en] = open.both(|page| standing(page).unwrap());
    assert!(matches!(&fr.text, StandingText::Plain(text) if text.contains("12")));
    assert_eq!(fr.author.as_deref(), Some("Observé par HoneyPot"));
    // The tests are the text: they are not told twice.
    assert_eq!(texts(&fr.facts), ["3 fichiers dans la tâche"]);
    assert_eq!(texts(&en.facts), ["3 files in the task"]);
    assert_eq!(fr.facts[0].opens, Some(Opens::TaskFiles));
    // And the note says it best.
    open.logbook.standing = Some(stands("One step is left", Actor::Concierge, 5));
    let [fr, en] = open.both(|page| standing(page).unwrap());
    assert_eq!(
        (fr.title.as_str(), en.title.as_str()),
        ("Où ça en est", "Where it stands")
    );
    assert_eq!(fr.text, StandingText::Plain("One step is left.".into()));
    assert_eq!(fr.author.as_deref(), Some("Écrit par le concierge"));
    assert_eq!(fr.when, Some(at(5)));
    assert_eq!(fr.facts.len(), 2);
}

#[test]
fn an_old_note_gives_way_to_what_happens_now() {
    let tell = |open: &Open| open.both(|page| standing(page).unwrap());
    let mut open = Open::running();
    open.logbook.standing = Some(stands("One step is left", Actor::Concierge, 60));
    // Nothing newer is known: the note stays.
    let [fr, _] = tell(&open);
    assert_eq!(fr.before, None);
    open.one.glance().action = Some(action("Edit", Activity::Editing, "board.rs", 3));
    let [fr, en] = tell(&open);
    assert!(matches!(&fr.text, StandingText::Plain(text) if text.contains("board.rs")));
    assert_eq!(fr.when, Some(at(3)));
    let before = Some(format!("Avant, {} : One step is left.", at(60)));
    assert_eq!(fr.before, before);
    assert!(en.before.unwrap().starts_with("Before, "));
    // Words say more than an action.
    open.one.glance().said = Some(said("It works.", 20));
    let [fr, _] = tell(&open);
    assert_eq!(fr.text, StandingText::Quote("« It works. »".into()));
    assert!(fr.before.is_some());
    // Older than the note: nothing changed since.
    open.one.glance().action = None;
    open.logbook.standing = Some(stands("One step is left", Actor::Concierge, 5));
    assert_eq!(tell(&open)[0].before, None);
}

#[test]
fn a_finished_task_says_what_was_done() {
    let mut open = Open::idle(ExecutionStatus::Succeeded);
    let tell = |open: &Open| open.both(|page| standing(page).unwrap());
    let [fr, en] = tell(&open);
    assert_ne!(fr.title, en.title);
    assert!(matches!(&fr.text, StandingText::Plain(text) if !text.is_empty()));
    assert_eq!(fr.author, None);
    open.one.glance().said = Some(said("It works.", 20));
    assert_eq!(
        tell(&open)[0].text,
        StandingText::Quote("« It works. »".into())
    );
    open.logbook.standing = Some(stands("All is done.", Actor::Human, 5));
    let [fr, _] = tell(&open);
    assert_eq!(fr.text, StandingText::Plain("All is done.".into()));
    assert_eq!(fr.author, Some(format!("Corrigé par toi, {}", at(5))));
    open.documents = vec![document("summary", "The new menu", 1)];
    let [fr, en] = tell(&open);
    assert!(matches!(&fr.text, StandingText::Document { name, .. } if name == "summary"));
    assert_eq!(
        fr.author.as_deref(),
        Some("Texte du document « The new menu »")
    );
    assert_ne!(fr.author, en.author);
}

// ------------------------------------------------------------ the report of a run

fn result(fields: Value) -> TaskResult {
    let mut all = json!({
        "target": { "task": "t-1" }, "work": null, "status": "succeeded", "document": null,
        "said": null, "files": null, "tests": null,
        "points": { "todo": 0, "to_check": 0, "handled": 0, "verified": 0, "dropped": 0,
                    "total": 0 },
        "questions": { "open": 0, "answered": 0, "total": 0 },
        "stale": null, "failure": null,
    });
    for (key, value) in fields.as_object().unwrap() {
        all[key] = value.clone();
    }
    serde_json::from_value(all).expect("a result")
}

fn told(result: &TaskResult, depth: Depth) -> [Report; 2] {
    both(|| report(result, depth, noon()).expect("a report"))
}

fn written(work: &str) -> TaskResult {
    let mut result = result(json!({
        "work": work,
        "document": { "name": "plan", "kind": "plan", "title": "Menu plan", "summary": "4 steps.",
                      "version": 3, "last_version": 3, "at": ago(20), "by": { "by": "human" } },
        "files": files(2, true), "tests": passed(12, 15), "stale": 3,
        "questions": { "open": 2, "answered": 0, "total": 2 },
        "orphans": ["a.md", "b.md"],
    }));
    result.author = Some(dev());
    result
}

#[test]
fn a_report_says_more_at_each_depth() {
    let result = written("correction");
    let [fr, _] = told(&result, Depth::TwoLines);
    assert_eq!(
        fr.two_lines(),
        ("Menu plan".into(), Some("4 steps.".into()))
    );
    assert_eq!((fr.author, fr.stale, fr.questions), (None, None, None));
    let [fr, en] = told(&result, Depth::Task);
    assert_eq!(fr.author, Some(format!("Dev, version 3, {}", at(20))));
    assert_eq!(fr.stale.as_deref(), Some("Le code a changé 3 fois depuis"));
    assert_eq!(en.stale.as_deref(), Some("The code changed 3 times since"));
    assert!(fr.questions.unwrap().contains('2'));
    assert_eq!((fr.orphans, fr.facts.len()), (None, 2));
    let [fr, _] = told(&result, Depth::Review);
    assert_eq!(
        fr.orphans.as_deref(),
        Some("Écrits mais pas publiés : a.md et b.md")
    );
    let version = 3;
    let name = "plan".to_owned();
    assert_eq!(fr.opens, Some(Opens::Document { name, version }));
}

#[test]
fn of_a_text_the_changed_files_wait_for_the_review() {
    let plan = written("plan");
    assert!(told(&plan, Depth::Task)[0].facts.is_empty());
    assert_eq!(told(&plan, Depth::Review)[0].facts.len(), 2);
}

#[test]
fn a_failed_run_says_where_and_what_can_be_done() {
    let failed = result(json!({
        "status": "failed",
        "failure": { "step": "Tests", "reason": "two tests fail\nlog", "checkpoint": true },
    }));
    let [fr, en] = told(&failed, Depth::Task);
    assert_ne!(fr.title, en.title);
    assert!(
        fr.text.clone().unwrap().ends_with("two tests fail."),
        "{:?}",
        fr.text
    );
    let detail = fr.failed.unwrap();
    assert!(detail.step.unwrap().contains("Tests"));
    assert!(detail.checkpoint.unwrap().contains("tu peux y revenir"));
    let [short, _] = told(&failed, Depth::TwoLines);
    assert_eq!(short.failed, None);
    assert!(short.text.is_some());
    // Nothing known of the failure: its title still says it.
    let failed = result(json!({ "status": "failed",
        "failure": { "step": null, "reason": null, "checkpoint": false } }));
    assert_eq!(told(&failed, Depth::Task)[0].text, None);
}

#[test]
fn without_a_document_the_agent_is_quoted_and_nothing_is_no_report() {
    let quoted = result(json!({ "said": said("It works.", 9) }));
    let [fr, en] = told(&quoted, Depth::Task);
    assert_eq!(fr.text.as_deref(), Some("« It works. »"));
    assert_eq!(en.text.as_deref(), Some("“It works.”"));
    assert!(fr.author.unwrap().contains("Dev"));
    // Only facts: they are the second line.
    let bare = result(json!({ "files": files(2, true) }));
    let (_, second) = told(&bare, Depth::TwoLines)[0].two_lines();
    assert!(second.unwrap().contains('2'));
    for depth in [Depth::TwoLines, Depth::Task, Depth::Review] {
        assert_eq!(report(&result(json!({})), depth, noon()), None);
    }
}
