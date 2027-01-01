//! A document, version after version, as its journal tells it.

use super::*;
use crate::event::{
    AnswerDelivery, DocumentAnswerDelivery, DocumentDiscussed, DocumentQuestion,
    DocumentQuestionAnswered, QuestionOption, TaskEvent,
};
use crate::projection::test_util::envelopes;
use crate::projection::{Projection, TaskState};

fn agent(id: &str) -> AgentRef {
    AgentRef {
        execution: "e1".into(),
        agent: id.into(),
    }
}

fn published(by: Actor, version: u32) -> TaskEvent {
    TaskEvent::DocumentPublished {
        document: "audit".into(),
        kind: DocumentKind::Audit,
        title: "Audit".into(),
        summary: format!("Version {version}"),
        version,
        by,
        items: Vec::new(),
        execution: None,
        step: None,
        code: None,
        questions: Vec::new(),
        tries: Vec::new(),
    }
}

fn with_items(event: TaskEvent, declared: Vec<ItemSpec>) -> TaskEvent {
    let TaskEvent::DocumentPublished {
        document,
        kind,
        title,
        summary,
        version,
        by,
        execution,
        step,
        code,
        questions,
        tries,
        ..
    } = event
    else {
        unreachable!()
    };
    TaskEvent::DocumentPublished {
        document,
        kind,
        title,
        summary,
        version,
        by,
        items: declared,
        execution,
        step,
        code,
        questions,
        tries,
    }
}

fn asking(by: Actor, version: u32, asked: Vec<DocumentQuestion>) -> TaskEvent {
    let mut event = published(by, version);
    if let TaskEvent::DocumentPublished { questions, .. } = &mut event {
        *questions = asked;
    }
    event
}

fn question(id: &str, text: &str) -> DocumentQuestion {
    DocumentQuestion {
        id: id.into(),
        text: text.into(),
        why: String::new(),
        options: vec![
            QuestionOption {
                id: "yes".into(),
                label: "Yes, all of them".into(),
            },
            QuestionOption {
                id: "no".into(),
                label: "No".into(),
            },
        ],
        recommended: None,
    }
}

fn answered(question: &str, option: Option<&str>, text: Option<&str>) -> TaskEvent {
    TaskEvent::DocumentQuestionAnswered(DocumentQuestionAnswered {
        document: "audit".into(),
        question: question.into(),
        option: option.map(Into::into),
        text: text.map(Into::into),
        by: Actor::Human,
    })
}

fn sent(question: &str, status: AnswerDelivery) -> TaskEvent {
    TaskEvent::DocumentAnswerDelivery(DocumentAnswerDelivery {
        document: "audit".into(),
        question: question.into(),
        to: agent("dev-1"),
        message: "m1".into(),
        status,
        moving: false,
    })
}

fn audit(events: Vec<TaskEvent>) -> DocumentRecord {
    TaskState::replay(&envelopes(events)).documents["audit"].clone()
}

#[test]
fn a_document_keeps_its_items_across_versions() {
    let (me, dev) = (Actor::Agent(agent("auditor-1")), agent("dev-1"));
    let item = |id: &str, title: &str| ItemSpec {
        id: id.into(),
        title: title.into(),
        severity: Some("high".into()),
        waits_for: Vec::new(),
        files: Vec::new(),
    };
    let updated = |status, by: &Actor, agent: Option<&AgentRef>| TaskEvent::ItemUpdated {
        document: "audit".into(),
        item: "F1".into(),
        status,
        by: by.clone(),
        note: None,
        agent: agent.cloned(),
    };
    let first = vec![item("F1", "Slow query"), item("F2", "Big images")];
    let audit = audit(vec![
        with_items(published(me.clone(), 1), first),
        updated(ItemStatus::Doing, &me, Some(&dev)),
        updated(ItemStatus::Done, &Actor::Agent(dev.clone()), None),
        TaskEvent::ItemCommented {
            document: "audit".into(),
            item: "F1".into(),
            text: "Nice".into(),
            by: Actor::Human,
        },
        with_items(published(me, 2), vec![item("F1", "Slow login query")]),
    ]);
    assert_eq!((audit.version, audit.summary.as_str()), (2, "Version 2"));
    assert_eq!(audit.items.len(), 2, "a dropped line is not a dropped item");
    let f1 = audit.item("F1").unwrap();
    assert_eq!(
        (f1.title.as_str(), f1.status),
        ("Slow login query", ItemStatus::Done)
    );
    assert_eq!(f1.agent.as_ref(), Some(&dev));
    assert_eq!(f1.done_by, Some(Actor::Agent(dev)));
    assert_eq!(f1.log.len(), 3);
    let counts = audit.counts();
    assert_eq!((counts.total, counts.todo, counts.handled()), (2, 1, 1));
}

#[test]
fn a_version_of_the_human_stays_the_result_of_the_run_they_corrected() {
    let record = audit(vec![
        published(Actor::Agent(agent("dev-1")), 1),
        published(Actor::Human, 2),
    ]);
    let runs: Vec<_> = record
        .versions
        .iter()
        .map(|v| v.execution.clone())
        .collect();
    assert_eq!(runs, [Some("e1".into()), Some("e1".into())]);
    assert_eq!(record.versions[1].by, Actor::Human);
}

#[test]
fn an_old_line_of_the_journal_still_reads() {
    let old = r#"{"type":"document_published","document":"audit","title":"A","summary":"",
        "version":1,"by":{"by":"agent","execution":"e9","agent":"dev-1"}}"#;
    let event: TaskEvent = serde_json::from_str(old).unwrap();
    let record = audit(vec![event]);
    assert_eq!(record.versions[0].execution, Some("e9".into()));
    assert!(record.questions.is_empty());
}

#[test]
fn an_answered_question_is_never_asked_again() {
    let me = || Actor::Agent(agent("dev-1"));
    let record = audit(vec![
        asking(
            me(),
            1,
            vec![question("q1", "Delete?"), question("q2", "Keep?")],
        ),
        answered("q1", Some("no"), Some("Not before June")),
        // `q1` is asked again with other words, `q2` is gone, `q3` is new.
        asking(
            me(),
            2,
            vec![question("q1", "Really?"), question("q3", "When?")],
        ),
    ]);
    let ids: Vec<_> = record.questions.iter().map(|q| &*q.question.id).collect();
    assert_eq!(ids, ["q1", "q3"]);
    let first = record.question("q1").unwrap();
    assert_eq!(
        (first.question.text.as_str(), first.version),
        ("Delete?", 1)
    );
    assert_eq!(first.answer_words().unwrap(), "No\n\nNot before June");
    assert_eq!(record.question("q3").unwrap().version, 2);
    assert_eq!(record.open_questions().count(), 1);
}

#[test]
fn a_question_whose_answer_was_taken_back_may_be_asked_otherwise() {
    let me = || Actor::Agent(agent("dev-1"));
    let after = |asked: Vec<DocumentQuestion>| {
        audit(vec![
            asking(me(), 1, vec![question("q1", "Delete?")]),
            answered("q1", Some("no"), None),
            sent("q1", AnswerDelivery::Removed),
            asking(me(), 2, asked),
        ])
    };
    assert_eq!(after(Vec::new()).questions, []);
    let other = after(vec![question("q1", "Really?")]);
    assert_eq!(other.questions[0].question.text, "Really?");
    assert_eq!(other.questions[0].answer, None);
    let same = after(vec![question("q1", "Delete?")]);
    assert!(same.questions[0].answer.is_some() && same.questions[0].needs_answer());
}

#[test]
fn a_message_to_the_agent_stands_for_an_answer_until_it_asks_again() {
    let me = || Actor::Agent(agent("dev-1"));
    let asked = || {
        asking(
            me(),
            1,
            vec![question("q1", "Delete?"), question("q2", "When?")],
        )
    };
    let discussed = |taken_back| {
        TaskEvent::DocumentDiscussed(DocumentDiscussed {
            document: "audit".into(),
            with: agent("dev-1"),
            message: "m1".into(),
            taken_back,
        })
    };
    let open = |events: Vec<TaskEvent>| {
        let record = audit(events);
        let open = record.open_questions().map(|q| q.question.id.clone());
        open.collect::<Vec<_>>()
    };
    assert_eq!(open(vec![asked(), discussed(false)]), [""; 0]);
    // The agent never read it.
    assert_eq!(
        open(vec![asked(), discussed(false), discussed(true)]),
        ["q1", "q2"]
    );
    // It read it, and still needs one of them.
    let again = asking(me(), 2, vec![question("q2", "When?")]);
    let events = vec![asked(), discussed(false), again];
    assert_eq!(open(events.clone()), ["q2"]);
    assert_eq!(audit(events).questions.len(), 2);
    // The card answers it all the same.
    let events = vec![asked(), discussed(false), answered("q1", Some("no"), None)];
    assert!(audit(events).questions[0].is_answered());
}

#[test]
fn an_answer_follows_its_message() {
    let me = Actor::Agent(agent("dev-1"));
    let mut events = vec![
        asking(me, 1, vec![question("q1", "Delete?")]),
        answered("q1", Some("no"), None),
        sent("q1", AnswerDelivery::Waiting),
    ];
    let answer = |events: &[TaskEvent]| {
        let record = audit(events.to_vec());
        record.questions[0].answer.clone().unwrap()
    };
    assert!(!answer(&events).is_delivered());
    // Another answer in its place: the message of the first one says nothing about it.
    events.push(answered("q1", Some("yes"), None));
    assert_eq!(answer(&events).sent, None);
    events.push(sent("q1", AnswerDelivery::Delivered));
    assert!(answer(&events).is_delivered());
}
