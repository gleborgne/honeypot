//! The texts of every task of the demo: the state of each one is there, and nothing is left unsaid.

use honeypot_client::board::BoardClient;
use honeypot_client::mock::MockClient;
use honeypot_client::results::ResultsClient;
use honeypot_core::projection::ResultTarget;

use super::sample::Open;
use super::*;

fn talk(page: &Page<'_>) -> HomeTalk {
    let blocks = blocks(page.thread, page.runs, page.now());
    home_talk(blocks, page.scene.inbox, &page.row.task.id)
}

#[test]
fn no_text_of_the_demo_misses_its_words() {
    let client = MockClient::new();
    for task in client.board().unwrap() {
        let target = ResultTarget {
            task: task.id.clone(),
            execution: None,
            version: None,
        };
        let result = client.result(&target).ok();
        let open = Open::demo(&client, task);
        for told in open.both(|page| {
            let report = result.as_ref();
            let report = report.and_then(|r| report_of(r, page));
            let waits = waits(page, &talk(page));
            format!("{:#?}", (logbook(page), standing(page), waits, report))
        }) {
            let raw = told
                .lines()
                .find(|l| l.contains("\"ui.") || l.contains("%{"));
            assert_eq!(raw, None, "{}", open.one.task.id);
        }
    }
}

fn report_of(result: &honeypot_client::TaskResult, page: &Page<'_>) -> Option<Report> {
    report(result, Depth::Review, page.now())
}

#[test]
fn the_demo_has_each_state_of_the_page() {
    let client = MockClient::new();
    let open = |id: &str| {
        let mut tasks = client.board().unwrap().into_iter();
        Open::demo(&client, tasks.find(|t| t.id.as_str() == id).unwrap())
    };
    // A noted batch, then one in progress since the message of the human.
    let view = open("t-azure").on(logbook);
    let current = view.current.unwrap();
    assert_eq!((view.cards.len(), current.number), (1, 2));
    assert!(current.asked.is_some());
    // Finished: nothing left, and the summary says what was done.
    let done = open("t-webhook");
    let card = done.on(logbook).cards.pop().unwrap();
    assert!(card.rows.iter().any(|row| row.part == Part::Left));
    let text = done.on(standing).unwrap().text;
    assert!(matches!(text, StandingText::Document { .. }));
    // The concierge is off.
    let quiet = open("t-cache").on(logbook);
    assert_eq!((quiet.unavailable, quiet.cards.len()), (None, 1));
    assert_eq!(quiet.cards[0].tools.redo, None);
}

/// The Board, the list and the phone say the number of the page.
#[test]
fn every_screen_counts_the_same_questions() {
    let client = MockClient::new();
    let mut counts = Vec::new();
    for task in client.board().unwrap() {
        let open = Open::demo(&client, task);
        let (page, board) = open.on(|page| {
            let list = waits(page, &talk(page)).list;
            (
                list.iter().filter(|w| w.asks()).count(),
                page.row.to_decide(),
            )
        });
        assert_eq!(page, board, "{}", open.one.task.id);
        counts.push((open.one.task.id.to_string(), page));
    }
    assert!(counts.contains(&("t-vague".to_owned(), 2)), "{counts:?}");
}
