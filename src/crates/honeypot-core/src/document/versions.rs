//! The versions of a document: who wrote each one, for which run, over which code.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Actor, DocumentKind, DocumentRecord, ItemSpec};
use crate::event::{DocumentQuestion, DocumentTry};
use crate::{ExecutionId, StepId};

/// Most versions told apart: the latest ones, and the last one of each run, which is its result.
/// The files of the others stay.
const MAX_VERSIONS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionRecord {
    pub version: u32,
    pub at: Timestamp,
    pub by: Actor,
    pub kind: DocumentKind,
    pub title: String,
    pub summary: String,
    /// The run it is a result of. A version of the human stays the result of the run whose text
    /// they corrected.
    #[serde(default)]
    pub execution: Option<ExecutionId>,
    #[serde(default)]
    pub step: Option<StepId>,
    /// The code the author had before its eyes: a commit, or the id of a tree.
    #[serde(default)]
    pub code: Option<String>,
}

/// What a `DocumentPublished` says.
pub(crate) struct Publication<'a> {
    pub kind: DocumentKind,
    pub title: &'a str,
    pub summary: &'a str,
    pub version: u32,
    pub by: &'a Actor,
    pub items: &'a [ItemSpec],
    pub execution: Option<&'a ExecutionId>,
    pub step: Option<&'a StepId>,
    pub code: Option<&'a str>,
    pub questions: &'a [DocumentQuestion],
    pub tries: &'a [DocumentTry],
}

impl DocumentRecord {
    pub(crate) fn publish(&mut self, at: Timestamp, new: &Publication<'_>) {
        let before = self.versions.last().and_then(|v| v.execution.clone());
        // Journals written before the versions named their run: an agent works in one.
        let execution = new
            .execution
            .or_else(|| new.by.agent().map(|a| &a.execution))
            .cloned()
            .or(before);
        self.kind = new.kind;
        new.title.clone_into(&mut self.title);
        new.summary.clone_into(&mut self.summary);
        self.version = new.version;
        self.updated_by = new.by.clone();
        self.updated_at = at;
        self.declare(at, new.items);
        self.ask(at, new.version, execution.as_ref(), new.questions);
        self.declare_tries(at, new.tries);
        self.versions.push(VersionRecord {
            version: new.version,
            at,
            by: new.by.clone(),
            kind: new.kind,
            title: self.title.clone(),
            summary: self.summary.clone(),
            execution,
            step: new.step.cloned(),
            code: new.code.map(str::to_owned),
        });
        self.forget_versions();
    }

    fn forget_versions(&mut self) {
        while self.versions.len() > MAX_VERSIONS {
            let replaced = |(at, version): (usize, &VersionRecord)| {
                let mut later = self.versions[at + 1..].iter();
                later.any(|v| v.execution == version.execution)
            };
            let Some(oldest) = self.versions.iter().enumerate().position(replaced) else {
                return;
            };
            self.versions.remove(oldest);
        }
    }
}
