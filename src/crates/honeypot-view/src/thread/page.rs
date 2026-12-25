//! What the page of a task knows, for the texts made from several answers of the service.

use honeypot_client::api;
use honeypot_client::board::{Author, DocumentSummary, RunAgents, TaskThread};
use honeypot_client::logbook::Logbook;
use honeypot_client::results::TaskQuestion;
use honeypot_core::Actor;
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use crate::board::{Row, Scene, at_words, at_work};
use crate::viewmodel::first_names;

/// What is not known yet is empty: the texts then say less, never something wrong.
#[derive(Debug, Clone, Copy)]
pub struct Page<'a> {
    pub row: &'a Row,
    pub scene: &'a Scene<'a>,
    pub logbook: &'a Logbook,
    pub thread: &'a TaskThread,
    pub runs: &'a [RunAgents],
    pub documents: &'a [DocumentSummary],
    /// Those of all the documents of the task.
    pub questions: &'a [TaskQuestion],
    /// HoneyPot does not answer any more: when it last did.
    pub cut: Option<Timestamp>,
}

impl Page<'_> {
    pub(super) fn now(&self) -> Timestamp {
        self.scene.now
    }

    /// Somebody works on it, as far as HoneyPot knows.
    pub(super) fn works(&self) -> bool {
        at_work(&self.row.task) > 0
    }

    /// Closed or finished, and no agent lives any more.
    pub(super) fn is_over(&self) -> bool {
        let task = &self.row.task;
        let mut agents = self.runs.iter().flat_map(|run| &run.agents);
        (task.closed_at.is_some() || task.status.is_some_and(api::is_final))
            && !self.works()
            && !agents.any(|agent| agent.status.is_live())
    }

    pub(super) fn document(&self, name: &str) -> Option<&DocumentSummary> {
        self.documents.iter().find(|d| d.name == name)
    }

    /// Who wrote a document. `None` when it is not known yet.
    pub(super) fn author(&self, document: &str) -> Option<&Author> {
        self.document(document).map(|d| &d.updated_by)
    }
}

/// "Written by the concierge", "Corrected by you, at 10:52".
pub(super) fn written_by(actor: &Actor, at: Timestamp, now: Timestamp) -> String {
    match actor {
        Actor::Human => trf("ui.logbook.by_you", &[("when", at_words(at, now))]),
        Actor::Concierge => tr("ui.logbook.by_concierge"),
        Actor::Agent(agent) => trf(
            "ui.logbook.by_agent",
            &[("who", honeypot_client::board::spoken(&agent.agent))],
        ),
    }
}

/// "12", "12 and 14", "9, 12 and 14".
pub(crate) fn listed(words: &[String]) -> String {
    match words {
        [first @ .., before, last] if !first.is_empty() => {
            let end = first_names(&[before.clone(), last.clone()]).unwrap_or_default();
            format!("{}, {end}", first.join(", "))
        }
        words => first_names(words).unwrap_or_default(),
    }
}
