//! The code around the gates of a run: what the open one started from, what was changed by
//! hand, and what the last review saw.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::execution::CheckpointRecord;
use crate::event::{GateAnswered, GateOpened, HandEdits, RepoMark, ReviewNote};
use crate::{RequestId, StepId, StepState};

/// See the module.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Gates {
    /// The gate that waits, with the code as it was when it opened.
    #[serde(default)]
    pub open: Option<GateOpened>,
    /// A gate that waits while an agent works again for the human: what changes is not theirs.
    #[serde(default)]
    pub suspended: Option<StepId>,
    /// Oldest first.
    #[serde(default)]
    pub hand_edits: Vec<HandEditsRecord>,
    #[serde(default)]
    pub last_review: Option<LastReview>,
}

/// Files the human changed at a gate, and what became of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandEditsRecord {
    pub seq: u64,
    pub edits: HandEdits,
    /// Repository -> ref that holds these files, when the code was put back to an earlier
    /// moment since.
    #[serde(default)]
    pub put_aside: BTreeMap<String, String>,
}

/// The last review the human answered in this run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastReview {
    pub request: RequestId,
    pub step: StepId,
    pub at: Timestamp,
    pub repos: Vec<RepoMark>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub comments: Vec<ReviewNote>,
}

impl Gates {
    pub(super) fn opened(&mut self, gate: &GateOpened) {
        self.open = Some(gate.clone());
        self.suspended = None;
    }

    pub(super) fn edited(&mut self, edits: &HandEdits, seq: u64) {
        self.open = None;
        self.suspended = Some(edits.step.clone());
        if !edits.repos.is_empty() {
            self.hand_edits.push(HandEditsRecord {
                seq,
                edits: edits.clone(),
                put_aside: BTreeMap::new(),
            });
        }
    }

    pub(super) fn answered(&mut self, gate: &GateAnswered, at: Timestamp) {
        self.open = None;
        self.suspended = None;
        if gate.review {
            self.last_review = Some(LastReview {
                request: gate.request.clone(),
                step: gate.step.clone(),
                at,
                repos: gate.repos.clone(),
                message: gate.message.clone(),
                comments: gate.comments.clone(),
            });
        }
    }

    /// Another step that runs changes the code: the gate starts again from there.
    pub(super) fn step_changed(&mut self, step: &StepId, state: StepState) {
        if state == StepState::Running {
            self.open.take_if(|gate| gate.step != *step);
            self.suspended.take_if(|gate| gate != step);
        }
    }

    /// The code of `repo` went back to the checkpoint of `step`: what was changed by hand
    /// after it is only in `safety` now.
    pub(super) fn restored(
        &mut self,
        checkpoints: &[CheckpointRecord],
        step: &StepId,
        repo: &str,
        safety: Option<&str>,
    ) {
        let Some(safety) = safety else {
            return;
        };
        let taken = checkpoints
            .iter()
            .rev()
            .find(|c| c.step == *step && c.repo == repo)
            .map_or(0, |c| c.seq);
        for record in &mut self.hand_edits {
            if record.seq > taken && record.edits.repos.iter().any(|r| r.repo == repo) {
                record
                    .put_aside
                    .entry(repo.to_owned())
                    .or_insert_with(|| safety.to_owned());
            }
        }
    }
}
