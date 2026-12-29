use honeypot_client::{TranscriptEntry, TranscriptItem};
use honeypot_core::project_conversation::{
    Card, CardAction, CardState, ConversationView, ProjectConversation, TaskNews,
};
use honeypot_core::project_memory::ProjectMemory;
use honeypot_core::pull_request::{
    FailedTest, FollowedPull, ProjectPulls, PullFix, PullRemark, PullRequest, PullTests,
};
use honeypot_core::repeat::{RepeatTime, Rhythm};
use honeypot_core::{Actor, KanbanColumn, MessageDelivery, TaskId};
use jiff::Timestamp;

use super::pulls::{can_repair, signs, why};
use super::rhythm::{read_clock, rhythm_words, write_clock};
use super::talk::{Piece, pieces};
use super::{Page, Sheet, size_words};

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

fn entry(second: i64, item: TranscriptItem) -> TranscriptEntry {
    TranscriptEntry {
        seq: second as u64,
        ts: at(second),
        item,
    }
}

fn human(second: i64) -> TranscriptEntry {
    entry(
        second,
        TranscriptItem::HumanMessage {
            id: second.to_string().into(),
            text: "Go".into(),
            attachments: Vec::new(),
            delivery: MessageDelivery::Immediate,
            delivered: true,
            from: Actor::Human,
        },
    )
}

fn agent(second: i64) -> TranscriptEntry {
    entry(
        second,
        TranscriptItem::AgentMessage {
            text: "Well".into(),
        },
    )
}

fn card(second: i64) -> Card {
    Card {
        id: second.to_string(),
        at: at(second),
        action: CardAction::NewTask {
            title: "Guide".into(),
            description: String::new(),
            success_criteria: Vec::new(),
        },
        state: CardState::Waiting,
    }
}

fn news(second: i64) -> TaskNews {
    TaskNews {
        task: TaskId::new(),
        title: "Guide".into(),
        column: KanbanColumn::Done,
        at: at(second),
    }
}

fn kinds(pieces: &[Piece]) -> String {
    let letter = |piece: &Piece| match piece {
        Piece::Said(messages) => messages.len().to_string(),
        Piece::Card(_) => "c".into(),
        Piece::News(_) => "n".into(),
    };
    pieces.iter().map(letter).collect::<Vec<_>>().join(" ")
}

#[test]
fn a_card_follows_the_turn_that_proposed_it() {
    let entries = [
        human(1),
        agent(2),
        agent(4),
        entry(5, TranscriptItem::TurnCompleted),
        human(8),
        agent(9),
    ];
    let view = ConversationView {
        conversation: ProjectConversation {
            cards: vec![card(3), card(10)],
            ..ProjectConversation::default()
        },
        news: vec![news(6)],
    };
    // The words of the first turn, its card, the news, then the second turn and its card.
    assert_eq!(kinds(&pieces(&entries, &view)), "2 c n 2 c");
    assert_eq!(kinds(&pieces(&[], &view)), "c n c");
    assert_eq!(kinds(&pieces(&[], &ConversationView::default())), "");
}

#[test]
fn an_hour_is_read_as_people_write_it() {
    for (text, read) in [
        ("9", Some((9, 0))),
        ("9h", Some((9, 0))),
        ("9 h 30", Some((9, 30))),
        ("09:30", Some((9, 30))),
        ("23:59", Some((23, 59))),
        ("24:00", None),
        ("9:60", None),
        ("-1", None),
        ("", None),
        ("soon", None),
    ] {
        assert_eq!(read_clock(text), read, "{text}");
    }
    assert_eq!(read_clock(&write_clock(7, 5)), Some((7, 5)));
}

#[test]
fn a_rhythm_is_one_sentence() {
    let words = |rhythm| {
        rhythm_words(&RepeatTime {
            rhythm,
            hour: 9,
            minute: 0,
        })
    };
    honeypot_i18n::set_locale("en");
    assert_eq!(words(Rhythm::Week { day: 1 }), "Every Monday, 9:00");
    assert_eq!(
        words(Rhythm::Month { day: 1 }),
        "On the 1st of each month, 9:00"
    );
}

fn pull(tests: PullTests) -> FollowedPull {
    let pull = PullRequest {
        head: "a".into(),
        tests,
        ..PullRequest::default()
    };
    FollowedPull::new(TaskId::new(), "Guide".into(), pull)
}

fn failing() -> PullTests {
    PullTests::Failed {
        failed: vec![FailedTest {
            name: "unit".into(),
            url: None,
        }],
    }
}

#[test]
fn a_pull_request_says_its_tests_then_where_it_stands() {
    assert_eq!(signs(&pull(PullTests::None)).len(), 1);
    assert_eq!(signs(&pull(PullTests::Passed)).len(), 2);
    // Failing tests say it all, until somebody repairs them.
    let mut fails = pull(failing());
    assert_eq!(signs(&fails).len(), 1);
    assert!(can_repair(&fails));
    assert!(!why(&fails).is_empty());
    fails.fix = Some(PullFix {
        since: at(1),
        head: "a".into(),
    });
    assert_eq!(signs(&fails).len(), 2);
    assert!(!can_repair(&fails));
}

#[test]
fn the_badges_count_what_the_pages_show() {
    let mut quiet = pull(PullTests::Passed);
    let mut asked = quiet.clone();
    asked.pull.remarks = vec![PullRemark {
        id: "r".into(),
        author: "camille".into(),
        text: "Why?".into(),
        file: None,
        line: None,
        trusted: true,
    }];
    quiet.pull.number = 2;
    let sheet = Sheet {
        memory: Some(ProjectMemory::default()),
        pulls: Some(ProjectPulls {
            pulls: vec![asked, quiet],
            ..ProjectPulls::default()
        }),
        ..Sheet::default()
    };
    assert_eq!(sheet.badge(Page::Pulls), 1);
    assert_eq!(sheet.badge(Page::Memory), 0);
    assert_eq!(sheet.badge(Page::Overview), 0);
    assert_eq!(Sheet::default().badge(Page::Pulls), 0);
}

#[test]
fn each_page_has_its_name() {
    for page in Page::ALL {
        assert_eq!(Page::from_name(page.name()), Some(page));
        assert_ne!(page.label(), format!("ui.sheet.page.{}", page.name()));
    }
    assert!(size_words(3_200).contains('3'));
}
