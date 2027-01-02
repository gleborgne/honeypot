//! The demo's board. The tasks are the cards of the demo; one of them ([`BIG_TASK`], the task
//! of the mockups) has everything: a thread, seven agents in their worktrees, documents with
//! their items, notes. The texts are user content, in French like the mockups.

use std::collections::BTreeMap;

use honeypot_core::projection::{QuestionAnswer, ThreadEntry, ThreadItem};
use honeypot_core::{Actor, HumanAnswer, HumanRequestKind, ProjectId, TaskId};
use jiff::Timestamp;

use super::{exec_id, mock_ago};
use crate::board::*;
use crate::*;

mod agents;
mod cases;
mod client;
mod conversations;
mod documents;
pub(super) mod glance;
mod many;
mod points;
mod pulse;
mod request_stands;
mod results;
mod tasks;
mod thread;

pub(super) use agents::{LOT_4, LOT_5, LOT_6, sessions, sessions_of};
use agents::{big_agents, runs_of};
pub(super) use conversations::sample_agent_chats;
use documents::{count, outcome, sample_documents, sample_notes};
pub use points::MockGuide;
pub(super) use points::{Points, sample_points};
use results::{document_mut, known};
use tasks::{board_task, runs};
use thread::{asking_agent, sample_thread, thread};

/// The task with every kind of content.
pub const BIG_TASK: &str = "t-vague";

/// The task linked to a group of projects.
pub const GROUP_TASK: &str = "t-certificats";

/// The parts of the demo tasks the cards do not hold.
pub(super) struct Demo {
    documents: Vec<DocumentDetail>,
    results: results::Results,
    /// Entries of the threads, besides the ones read from the cards and the decisions.
    threads: Vec<(TaskId, ThreadEntry)>,
    /// Links changed in the demo, or tasks linked to several projects.
    pub(super) links: BTreeMap<TaskId, Links>,
    next_entry: u32,
}

impl Demo {
    pub(super) fn new() -> Self {
        let mut documents = sample_documents();
        Self {
            results: results::Results::new(&mut documents),
            documents,
            threads: sample_thread(),
            links: BTreeMap::from([
                (
                    TaskId::from(BIG_TASK),
                    vec![
                        ProjectId::from("inwink-front"),
                        ProjectId::from("inwink-ui"),
                    ]
                    .into(),
                ),
                (
                    TaskId::from(GROUP_TASK),
                    Links {
                        projects: Vec::new(),
                        groups: vec!["g-inwink".into()],
                    },
                ),
            ]),
            next_entry: 1,
        }
    }

    fn push(&mut self, task: &TaskId, item: ThreadItem) {
        let id = format!("demo:{}", self.next_entry);
        self.next_entry += 1;
        self.threads.push((
            task.clone(),
            ThreadEntry {
                id,
                ts: Timestamp::now(),
                item,
            },
        ));
    }

    /// The human answered a question: the thread keeps both.
    pub(super) fn answered(&mut self, decision: &Decision, answer: &AnswerRequest) {
        let DecisionBody::Question { text, options } = &decision.body else {
            return;
        };
        let reply = match &answer.answer {
            Answer::Reply(text) => text.clone(),
            _ => return,
        };
        self.push(
            &decision.task,
            ThreadItem::Question {
                execution: decision.execution.clone(),
                request: decision.id.clone(),
                step: decision.step.clone(),
                agent: asking_agent(decision),
                ask: HumanRequestKind::AskHuman,
                prompt: text.clone(),
                options: options.clone(),
                missing: Vec::new(),
                answer: Some(QuestionAnswer {
                    answer: HumanAnswer::Reply { text: reply },
                    by: Actor::Human,
                    source: None,
                    message: None,
                    at: Timestamp::now(),
                }),
                withdrawn: false,
            },
        );
    }
}

impl Demo {
    /// A document of another task than [`BIG_TASK`].
    pub(super) fn add_document(&mut self, task: TaskId, document: DocumentDetail) {
        self.results.documents.push((task, document));
    }
}

fn at(minutes: i64) -> String {
    mock_ago(minutes * 60).to_string()
}

fn read<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).expect("demo data")
}

fn big_exec() -> ExecutionId {
    exec_id(BIG_TASK)
}

/// Minutes of the mockup's yesterday.
const YESTERDAY: i64 = 22 * 60;

use super::MockClient;
#[cfg(test)]
use honeypot_core::ItemStatus;

#[cfg(test)]
mod tests;
