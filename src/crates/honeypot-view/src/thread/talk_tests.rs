use std::collections::HashSet;

use honeypot_client::mock::MockClient;
use honeypot_client::mock::board::BIG_TASK;
use honeypot_client::{DiffKind, PlacesClient, ServiceClient, board::BoardClient};
use honeypot_core::projection::{TranscriptEntry, TranscriptItem};
use honeypot_core::{AccessMode, Actor, AgentRef, MessageDelivery, SessionSettings, TaskId};
use serde_json::json;

use super::*;

const MINUTE: i64 = 60;

fn human(text: &str, delivery: MessageDelivery, delivered: bool) -> TranscriptItem {
    TranscriptItem::HumanMessage {
        id: text.into(),
        text: text.into(),
        attachments: Vec::new(),
        delivery,
        delivered,
        from: Actor::Human,
    }
}

fn asks(text: &str) -> TranscriptItem {
    human(text, MessageDelivery::Immediate, true)
}

fn says(text: &str) -> TranscriptItem {
    TranscriptItem::AgentMessage { text: text.into() }
}

fn call(tool: &str, input: serde_json::Value, output: Option<serde_json::Value>) -> TranscriptItem {
    TranscriptItem::ToolCall {
        call_id: None,
        tool: tool.into(),
        input,
        output,
        is_error: false,
        ended_at: None,
        attachments: Vec::new(),
    }
}

/// One entry per minute, numbered from 1.
fn journal(items: Vec<TranscriptItem>) -> Vec<TranscriptEntry> {
    let start: Timestamp = "2026-12-03T10:00:00Z".parse().unwrap();
    (1..)
        .zip(items)
        .map(|(seq, item)| {
            let at = start + jiff::SignedDuration::from_secs(seq as i64 * MINUTE);
            TranscriptEntry { seq, ts: at, item }
        })
        .collect()
}

fn two_turns() -> Vec<TranscriptEntry> {
    journal(vec![
        asks("Fix the cache"),
        says("I look."),
        call(
            "Read",
            json!({ "file_path": "/w/a.rs" }),
            Some("one\ntwo\n".into()),
        ),
        call(
            "Edit",
            json!({ "file_path": "/w/a.rs", "old_string": "x", "new_string": "y\nz" }),
            Some("ok".into()),
        ),
        says("**Done**, the cache works."),
        TranscriptItem::TurnCompleted,
        asks("And the tests?"),
        call(
            "Bash",
            json!({ "command": "cargo test", "description": "Runs the tests" }),
            None,
        ),
    ])
}

fn roots() -> Vec<String> {
    vec!["/w".into()]
}

#[test]
fn logbook_quotes_reveal_the_original_message_in_older_and_folded_turns() {
    let entries = two_turns();
    let talk = talk(&entries, &roots(), true);
    assert_eq!(talk.quoted_message(entries[0].ts), None);
    assert_eq!(talk.quoted_message(entries[4].ts).unwrap().block, 5);
    let hit = talk.quoted_message(entries[1].ts).unwrap();
    let mut opened = HashSet::new();
    open_for(&talk, hit, &mut opened);
    assert!(opened.contains(&Fold::Turn(1)));
    assert!(opened.contains(&Fold::Text(2)));
}

#[test]
fn a_turn_which_is_over_keeps_its_answer_and_folds_the_rest() {
    let talk = talk(&two_turns(), &roots(), true);
    assert_eq!(talk.turns.len(), 2);
    let first = &talk.turns[0];
    assert!(first.over && !talk.turns[1].over);
    assert_eq!((first.steps.len(), first.answer.len()), (2, 1));
    assert_eq!(first.seconds, 5 * MINUTE as u64);
    assert_eq!(
        first.files(),
        [WrittenFile {
            path: "a.rs".into(),
            added: 2,
            removed: 1
        }]
    );
    assert_eq!(talk.turns[1].running().unwrap().doing(), "Runs the tests");
    let marks = talk.marks();
    assert_eq!(marks[0].title.as_deref(), Some("Fix the cache"));
    assert_eq!(marks[0].text.as_deref(), Some("Done, the cache works."));
    assert_eq!(marks[1].text, None);
}

#[test]
fn a_turn_shows_with_its_neighbours() {
    assert_eq!(neighbours(20, 9), 8..13);
    assert_eq!(neighbours(20, 0), 0..5);
    assert_eq!(neighbours(20, 19), 15..20);
    assert_eq!(neighbours(3, 2), 0..3);
}

#[test]
fn a_stopped_agent_has_no_running_turn() {
    let talk = talk(&two_turns(), &roots(), false);
    assert!(talk.turns[1].over);
    assert_eq!(talk.turns[1].running(), None);
}

#[test]
fn a_stopped_turn_ends_with_a_note_and_the_next_message_opens_another() {
    let change = |mode| TranscriptItem::SettingsChanged {
        settings: SessionSettings {
            mode,
            ..SessionSettings::default()
        },
    };
    let tool = || call("Read", json!({ "file_path": "/w/a.rs" }), None);
    let entries = journal(vec![
        asks("One"),
        says("I look."),
        tool(),
        TranscriptItem::TurnStopped,
        human("Two", MessageDelivery::NextTurn, true),
        tool(),
        change(AccessMode::Full),
        change(AccessMode::Full),
    ]);
    let talk = talk(&entries, &[], true);
    let titles: Vec<_> = talk.marks().into_iter().map(|m| m.title.unwrap()).collect();
    assert_eq!(titles, ["One", "Two"]);
    let notes = |works: &[Work]| {
        let note = |w: &Work| match w {
            Work::Note { note, .. } => Some(note.clone()),
            _ => None,
        };
        works.iter().filter_map(note).collect::<Vec<_>>()
    };
    assert_eq!(notes(&talk.turns[0].answer), [Note::Stopped]);
    assert_eq!(talk.turns[0].steps.len(), 2);
    // Settings are said once, and do not hide what the agent does.
    assert_eq!(notes(&talk.turns[1].steps).len(), 1);
    assert!(talk.turns[1].running().is_some());
}

#[test]
fn a_talk_without_tools_has_nothing_to_fold() {
    let entries = journal(vec![asks("Hello"), says("Hi."), says("What can I do?")]);
    let talk = talk(&entries, &[], false);
    assert!(talk.turns[0].steps.is_empty());
    assert_eq!(talk.turns[0].answer.len(), 2);
}

#[test]
fn a_message_reads_where_the_agent_read_it() {
    let entries = journal(vec![
        asks("One"),
        says("First answer."),
        TranscriptItem::TurnCompleted,
        human("Two", MessageDelivery::NextTurn, true),
        says("Second answer."),
        human("Three", MessageDelivery::NextTurn, false),
    ]);
    let talk = talk(&entries, &[], true);
    let titles: Vec<_> = talk.marks().into_iter().map(|m| m.title.unwrap()).collect();
    assert_eq!(titles, ["One", "Two"]);
    assert_eq!(talk.turns[0].answer.len(), 1);
    assert!(matches!(&talk.waiting[..], [Work::Human { text, .. }] if text == "Three"));
}

#[test]
fn the_folded_steps_come_back_with_their_turn() {
    let talk = talk(&two_turns(), &roots(), true);
    let mut opened = HashSet::new();
    let kinds = |opened: &HashSet<Fold>, seen| {
        pieces(&talk, opened, seen)
            .iter()
            .map(|(_, p)| match p {
                Piece::New => 'n',
                Piece::Ask(_) => 'q',
                Piece::Summary { .. } => 's',
                Piece::Step(_) => '.',
                Piece::Answer { .. } => 'a',
            })
            .collect::<String>()
    };
    assert_eq!(kinds(&opened, None), "qsaq.");
    let hits = talk.find("TWO");
    assert_eq!(
        hits,
        [Hit {
            block: 3,
            line: Some(3)
        }]
    );
    open_for(&talk, hits[0], &mut opened);
    assert_eq!(kinds(&opened, None), "qs..aq.");
    assert!(opened.contains(&Fold::Line(3)));
}

#[test]
fn what_is_new_starts_with_its_question() {
    let talk = talk(&two_turns(), &roots(), true);
    let place = |seen| {
        pieces(&talk, &HashSet::new(), Some(seen))
            .iter()
            .position(|(_, p)| *p == Piece::New)
    };
    // Seen up to the first tool: the rest of the turn is new.
    assert_eq!(place(3), Some(1));
    assert_eq!(place(4), Some(2));
    assert_eq!(place(6), Some(3));
    assert_eq!(place(8), None);
}

#[test]
fn a_tool_line_says_what_it_did_and_opens_on_its_result() {
    let long: String = (0..300).map(|n| format!("{n}\n")).collect();
    let shot = json!([{ "type": "text", "text": "ok" },
        { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAEC" } }]);
    let entries = journal(vec![
        call(
            "Bash",
            json!({ "command": "cargo test" }),
            Some(json!(long)),
        ),
        call(
            "Read",
            json!({ "file_path": "/w/src/a.rs" }),
            Some(json!(long)),
        ),
        call(
            "Grep",
            json!({ "pattern": "fn main", "path": "/w" }),
            Some("a.rs".into()),
        ),
        call("mcp__shot", json!({}), Some(shot)),
        call(
            "Write",
            json!({ "file_path": "/w/b.rs", "content": "a\nb" }),
            Some("ok".into()),
        ),
    ]);
    let talk = talk(&entries, &roots(), false);
    let lines: Vec<&ToolLine> = talk.turns[0].tools().collect();
    let text = |line: &ToolLine| match &line.detail {
        Some(Detail::Text { text, .. }) => text.clone(),
        other => panic!("{other:?}"),
    };
    // The end of a command, the start of a file.
    assert!(text(lines[0]).ends_with("299"));
    assert!(text(lines[1]).starts_with("0\n1\n"));
    assert_eq!(text(lines[1]).lines().count(), 201);
    assert_eq!(
        (lines[1].what.as_str(), lines[1].read),
        ("src/a.rs", Some(300))
    );
    assert_eq!(
        (lines[2].verb, lines[2].what.as_str()),
        (Verb::Search, "fn main")
    );
    assert_eq!(lines[3].pictures[0].bytes(), Some(vec![0, 1, 2]));
    assert_eq!(
        (lines[4].added, lines[4].wrote.as_deref()),
        (2, Some("b.rs"))
    );
    assert!(
        matches!(&lines[4].detail, Some(Detail::Changes { lines, .. })
        if lines.iter().all(|l| l.kind == DiffKind::Added))
    );
    assert_eq!(talk.pictures().len(), 1);
}

#[test]
fn a_drawing_stays_with_the_answer_when_the_work_folds() {
    let file = |name: &str| honeypot_core::Attachment {
        id: name.into(),
        media_type: "image/png".into(),
        size: 3,
        file: name.into(),
    };
    let with = |tool: &str, name: &str| {
        let mut item = call(tool, json!({}), Some(json!([])));
        if let TranscriptItem::ToolCall { attachments, .. } = &mut item {
            attachments.push(file(name));
        }
        item
    };
    let entries = journal(vec![
        with("mcp__shot", "shot.png"),
        with("generate_image", "fox.png"),
        says("Here is the fox."),
        TranscriptItem::AgentImages {
            attachments: vec![file("cat.png")],
        },
    ]);
    let talk = talk(&entries, &roots(), false);
    let turn = &talk.turns[0];
    assert_eq!(turn.steps.len(), 1);
    let names = |work: &Work| match work {
        Work::Drawn { images, .. } => images[0].file.clone(),
        Work::Said { text, .. } => text.clone(),
        other => panic!("{other:?}"),
    };
    let answer: Vec<String> = turn.answer.iter().map(names).collect();
    // The screenshot is a view of the work: it folds with it.
    assert_eq!(answer, ["fox.png", "Here is the fox.", "cat.png"]);
    // Each picture counts once.
    assert!(turn.summary().1.contains('3'), "{:?}", turn.summary());
    let shown = talk.pictures();
    assert_eq!((shown[0].made.len(), shown[1].drawn.len()), (2, 1));
    assert_eq!(shown.len(), 2);
}

#[test]
fn the_demo_conversation_shows_every_kind_of_block() {
    let mock = MockClient::new();
    let task = TaskId::from(BIG_TASK);
    let execution = mock.task_agents(&task).unwrap()[0].execution.clone();
    let places = mock.places(&task).unwrap();
    let agent = AgentRef {
        execution: execution.clone(),
        agent: "lot-6".into(),
    };
    let place = agent_places(&places, &agent, None)[0];
    assert_eq!(place.id, "w-lot-6");
    let entries = mock.transcript(&execution, "lot-6").unwrap().entries;
    let talk = talk(&entries, std::slice::from_ref(&place.path), false);
    assert!(talk.turns.len() >= 3);
    assert!(talk.turns.iter().any(|t| failures_of(t) > 0));
    assert!(!talk.pictures().is_empty());
    assert!(!talk.turns.last().unwrap().files().is_empty());
}

fn failures_of(turn: &Turn) -> usize {
    turn.tools()
        .filter(|l| l.outcome == Outcome::Failed)
        .count()
}
