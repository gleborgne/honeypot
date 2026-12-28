//! The code around the gates of a run: what the open one started from, what was changed by
//! hand, and what the last review saw.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::execution::CheckpointRecord;
use crate::event::{
    GateAnswered, GateOpened, HandEdits, RepoEdits, RepoMark, ReviewNote, ReviewSeen,
};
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
    /// The latest snapshots of the code, as long as nothing HoneyPot runs changed it since: what
    /// the code was if its folder disappears.
    #[serde(default)]
    pub latest: Option<GateOpened>,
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
    /// Its line in the journal: what was changed by hand before it was before their eyes.
    #[serde(default)]
    pub seq: u64,
    pub request: RequestId,
    pub step: StepId,
    pub at: Timestamp,
    pub repos: Vec<RepoMark>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub comments: Vec<ReviewNote>,
    /// What they had before them, and what they decided for the open points.
    #[serde(default)]
    pub saw: ReviewSeen,
}

/// When the checkpoint that `step` goes back to was taken in `repo`. `None`: there is none, and
/// the code of that repository stays as it is.
fn taken_at(checkpoints: &[CheckpointRecord], step: &StepId, repo: &str) -> Option<u64> {
    let mut last = checkpoints.iter().rev();
    last.find(|c| c.step == *step && c.repo == repo)
        .map(|c| c.seq)
}

impl HandEditsRecord {
    /// These edits are in the code of `repo`, and leave it when it goes back to the moment
    /// `taken`.
    fn leaves(&self, repo: &str, taken: u64) -> bool {
        self.seq > taken
            && !self.put_aside.contains_key(repo)
            && self.edits.repos.iter().any(|r| r.repo == repo)
    }
}

impl Gates {
    /// See [`Self::latest`].
    pub fn marks(&self) -> &[RepoMark] {
        let latest = self.latest.as_ref().or(self.open.as_ref());
        latest.map_or(&[], |gate| &gate.repos)
    }

    /// What going back to the checkpoint of `step` takes out of the code: what was changed by
    /// hand since the gate opened (`now`), and before that, at this gate or another one.
    /// `restored` marks the same ones once it is done.
    pub fn would_leave(
        &self,
        checkpoints: &[CheckpointRecord],
        step: &StepId,
        now: &[RepoEdits],
    ) -> Vec<RepoEdits> {
        let mut out: BTreeMap<&str, RepoEdits> = BTreeMap::new();
        let before = self.hand_edits.iter().flat_map(|record| {
            let repos = record.edits.repos.iter();
            repos.map(move |edits| (Some(record), edits))
        });
        for (record, edits) in before.chain(now.iter().map(|edits| (None, edits))) {
            let Some(taken) = taken_at(checkpoints, step, &edits.repo) else {
                continue;
            };
            if record.is_some_and(|record| !record.leaves(&edits.repo, taken)) {
                continue;
            }
            match out.get_mut(edits.repo.as_str()) {
                Some(known) => known.add(edits),
                None => {
                    out.insert(&edits.repo, edits.clone());
                }
            }
        }
        out.into_values().collect()
    }

    pub(super) fn opened(&mut self, gate: &GateOpened) {
        self.open = Some(gate.clone());
        self.latest = Some(gate.clone());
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

    pub(super) fn answered(&mut self, gate: &GateAnswered, seq: u64, at: Timestamp) {
        self.open = None;
        self.suspended = None;
        self.latest = Some(GateOpened {
            step: gate.step.clone(),
            repos: gate.repos.clone(),
        });
        if gate.review {
            self.last_review = Some(LastReview {
                seq,
                request: gate.request.clone(),
                step: gate.step.clone(),
                at,
                repos: gate.repos.clone(),
                message: gate.message.clone(),
                comments: gate.comments.clone(),
                saw: gate.saw.clone(),
            });
        }
    }

    /// Another step that runs changes the code: the gate starts again from there.
    pub(super) fn step_changed(&mut self, step: &StepId, state: StepState) {
        if state == StepState::Running {
            self.open.take_if(|gate| gate.step != *step);
            self.latest.take_if(|gate| gate.step != *step);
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
        if let Some(latest) = &mut self.latest {
            latest.repos.retain(|mark| mark.repo != repo);
        }
        let Some(safety) = safety else {
            return;
        };
        let taken = taken_at(checkpoints, step, repo).unwrap_or(0);
        for record in &mut self.hand_edits {
            if record.leaves(repo, taken) {
                record.put_aside.insert(repo.to_owned(), safety.to_owned());
            }
        }
    }
}
