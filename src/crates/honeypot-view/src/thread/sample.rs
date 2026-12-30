//! The page of a task made by hand, at a fixed hour, for the tests of its texts.

use honeypot_client::ServiceClient;
use honeypot_client::board::{
    Author, BoardClient, BoardTask, DocumentSummary, RunAgents, TaskThread,
};
use honeypot_client::logbook::{Logbook, LogbookClient};
use honeypot_client::mock::MockClient;
use honeypot_client::results::{AskedQuestion, ResultsClient, TaskQuestion};
use honeypot_core::batch::{BatchFacts, BatchId, BatchNote, BatchOutcome};
use honeypot_core::projection::{BatchEntry, NoteRecord, Standing, ThreadEntry, ThreadItem};
use honeypot_core::{Actor, AgentRef, ExecutionStatus};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::Page;
use crate::board::tests::sample::{One, ago, both, noon};

pub struct Open {
    pub one: One,
    pub logbook: Logbook,
    pub thread: TaskThread,
    pub runs: Vec<RunAgents>,
    pub documents: Vec<DocumentSummary>,
    pub questions: Vec<TaskQuestion>,
    pub cut: Option<Timestamp>,
}

impl Open {
    fn of(one: One) -> Self {
        Self {
            one,
            logbook: Logbook::default(),
            thread: TaskThread::default(),
            runs: Vec::new(),
            documents: Vec::new(),
            questions: Vec::new(),
            cut: None,
        }
    }

    /// What a screen reads of a task of the demo.
    pub fn demo(client: &MockClient, task: BoardTask) -> Self {
        let id = task.id.clone();
        let inbox = client.inbox().unwrap();
        let now = Timestamp::now();
        Self {
            logbook: client.logbook(&id).unwrap(),
            thread: client.thread(&id).unwrap(),
            runs: client.task_agents(&id).unwrap(),
            documents: client.documents(&id).unwrap(),
            questions: client.task_questions(&id).unwrap(),
            ..Self::of(One { task, inbox, now })
        }
    }

    /// One agent works, nothing else is known.
    pub fn running() -> Self {
        Self::of(One::running())
    }

    pub fn idle(status: ExecutionStatus) -> Self {
        Self::of(One::running().idle(status))
    }

    pub fn batches(mut self, entries: impl IntoIterator<Item = BatchEntry>) -> Self {
        self.logbook.entries.extend(entries);
        self
    }

    pub fn says(mut self, minutes: i64, item: Value) -> Self {
        let item: ThreadItem = serde_json::from_value(item).expect("an entry");
        self.thread.entries.push(ThreadEntry {
            id: format!("x-1:{}", self.thread.entries.len()),
            ts: ago(minutes),
            item,
        });
        self
    }

    pub fn on<T>(&self, tell: impl FnOnce(&Page<'_>) -> T) -> T {
        self.one.on(|row, scene| {
            tell(&Page {
                row,
                scene,
                logbook: &self.logbook,
                thread: &self.thread,
                runs: &self.runs,
                documents: &self.documents,
                questions: &self.questions,
                cut: self.cut,
            })
        })
    }

    /// In French, then in English.
    pub fn both<T>(&self, tell: impl Fn(&Page<'_>) -> T) -> [T; 2] {
        both(|| self.on(&tell))
    }
}

/// A batch without a note, that ended `ended` minutes ago.
pub fn batch(number: u32, asked: &str, started: i64, ended: i64) -> BatchEntry {
    BatchEntry {
        batch: BatchId::new(&"x-1".into(), u64::from(number)),
        number,
        asked: vec![asked.to_owned()],
        started_at: ago(started),
        ended_at: ago(ended),
        outcome: BatchOutcome::Ended,
        facts: BatchFacts::default(),
        last_words: None,
        note: None,
    }
}

pub fn noted(entry: BatchEntry, by: Actor, note: BatchNote) -> BatchEntry {
    let at = entry.ended_at;
    BatchEntry {
        note: Some(NoteRecord { note, by, at }),
        ..entry
    }
}

pub fn note(done: &[&str], left: &[&str], decide: &[&str], now: &str) -> BatchNote {
    let lines = |texts: &[&str]| texts.iter().map(|&text| text.to_owned()).collect();
    BatchNote {
        focus: None,
        done: lines(done),
        left: lines(left),
        decide: lines(decide),
        now: (!now.is_empty()).then(|| now.to_owned()),
    }
}

pub fn stands(text: &str, by: Actor, minutes: i64) -> Standing {
    Standing {
        text: text.to_owned(),
        by,
        at: ago(minutes),
        batch: BatchId::new(&"x-1".into(), 1),
    }
}

pub fn dev() -> Author {
    Author {
        actor: Actor::Agent(AgentRef {
            execution: "x-1".into(),
            agent: "dev".to_owned(),
        }),
        name: Some("dev".to_owned()),
        label: Some("Dev".to_owned()),
        live: true,
    }
}

pub fn human() -> Author {
    Author {
        actor: Actor::Human,
        ..Author::default()
    }
}

pub fn document(name: &str, title: &str, version: u32) -> DocumentSummary {
    DocumentSummary {
        name: name.to_owned(),
        kind: honeypot_core::DocumentKind::Plan,
        title: title.to_owned(),
        summary: String::new(),
        version,
        author: dev(),
        updated_by: dev(),
        created_at: ago(90),
        updated_at: ago(30),
        counts: Default::default(),
        open_questions: 0,
        read_version: None,
        latest_report: false,
        changes_since: 0,
    }
}

/// "Keep the old menu?", asked 40 minutes ago; yes is recommended.
pub fn asked(answer: Option<Value>) -> AskedQuestion {
    let mut question = json!({
        "id": "q1", "text": "Keep the old menu?", "why": "It weighs 40 KB.",
        "options": [{ "id": "yes", "label": "Yes" }, { "id": "no", "label": "No" }],
        "recommended": "yes", "version": 2, "asked_at": ago(40),
    });
    question["answer"] = answer.unwrap_or_default();
    serde_json::from_value(question).expect("a question")
}

/// "No", 10 minutes ago.
pub fn answer(state: &str, can_change: bool) -> Value {
    json!({
        "option": "no", "by": { "by": "human" }, "at": ago(10), "state": state,
        "can_change": can_change,
        "to": { "by": "agent", "execution": "x-1", "agent": "dev", "label": "Dev" },
    })
}

pub fn of_plan(asked: AskedQuestion) -> TaskQuestion {
    TaskQuestion {
        document: "plan".to_owned(),
        title: "Menu plan".to_owned(),
        asked,
    }
}

/// How the views word an hour in French, for what the tests compare.
pub fn at(minutes: i64) -> String {
    let _here = honeypot_i18n::use_locale_here("fr");
    crate::board::at_words(ago(minutes), noon())
}
