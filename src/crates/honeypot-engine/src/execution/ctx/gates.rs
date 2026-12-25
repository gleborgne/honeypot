//! The code around a `human_gate`: what it was when the gate opened, what the human changed by
//! hand since, and what the agents are told about it (spec §8 "Reviewing the result").
//!
//! Nobody commits, restores or removes these edits here: they are read, and said.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::MutexGuard;

use honeypot_core::{
    ExecutionEvent, FileChange, GateAnswered, GateOpened, HandEdits, OpenPoints, RepoEdits,
    RequestId, ReviewNote, ReviewSeen, StepId,
};
use honeypot_workspace::marks::{self, Edits};

use crate::error::EngineError;
use crate::sync::lock;
use crate::workspace::WorkspaceMode;

use super::ExecutionCtx;

/// Files of one repository named in a prompt.
const MAX_TOLD: usize = 60;

/// What the human wrote on the changes, beside their answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewWords {
    /// The revision of the code they had before them ([`Edits::revision`]).
    pub seen: Option<String>,
    pub message: Option<String>,
    pub comments: Vec<ReviewNote>,
    /// Name of a document of the task -> the version they had before them.
    pub documents: BTreeMap<String, u32>,
    /// The points they judged.
    pub points: Vec<u64>,
    /// What becomes of the points still to do.
    pub open: Option<OpenPoints>,
}

/// What changed since the gate that waits opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateEdits {
    pub step: StepId,
    pub edits: Edits,
    /// The run works directly on the branch: another program may have changed the files.
    pub shared: bool,
    /// Other runs work in the same folder: the code cannot go back to a checkpoint.
    pub crowded: bool,
}

/// Nothing else happens to the gate of the run as long as this is held: no answer is taken in,
/// no agent starts to work for the human, no gate opens again. What looks at the code and then
/// writes down what it saw does both under one of these.
///
/// Lock order: `Services::reopening`, then this one, then the others (`Services::executions`,
/// `ExecutionCtx::talks`, `pending`, the journal). It is not re-entrant: what needs it takes it
/// as an argument instead of asking for it again.
pub(crate) struct GateHold<'a> {
    _held: MutexGuard<'a, ()>,
}

impl ExecutionCtx {
    pub fn hold_gate(&self) -> GateHold<'_> {
        GateHold {
            _held: lock(&self.gate_hold),
        }
    }

    /// The gate `step` waits for the human: keeps the code as it is now. A gate asked again
    /// after a restart keeps its first snapshot, so that what changed meanwhile is seen.
    fn open_gate(&self, _hold: &GateHold<'_>, step: &StepId) -> Result<(), EngineError> {
        let known = self.journal.with_state(|state| {
            state
                .gates
                .open
                .as_ref()
                .is_some_and(|gate| gate.step == *step)
        });
        if known {
            return Ok(());
        }
        let repos = self.mark_code()?;
        self.append(ExecutionEvent::GateOpened(GateOpened {
            step: step.clone(),
            repos,
        }))
    }

    /// The run reaches the gate `step`. An agent the human talks to may still be at work: the
    /// gate looks at the code once it is done.
    pub async fn wait_at_gate(&self, step: &StepId) -> Result<(), EngineError> {
        self.settle_point_marks().await;
        let hold = self.hold_gate();
        self.open_gate(&hold, step)?;
        if self.talking().is_empty() {
            return Ok(());
        }
        self.suspend_gate(&hold)
    }

    fn mark_code(&self) -> Result<Vec<honeypot_core::RepoMark>, EngineError> {
        // A journal line follows each snapshot: the number is never used twice.
        let name = marks::gate_checkpoint(self.journal.with_state(|state| state.last_seq));
        Ok(marks::mark(
            &self.workspace.places(),
            self.id.as_str(),
            &name,
        )?)
    }

    /// What changed since the open gate. `None` when no gate waits, or when an agent works for
    /// the human meanwhile: the changes are its own.
    pub fn gate_edits(&self) -> Result<Option<GateEdits>, EngineError> {
        self.edits_at_gate(&self.hold_gate())
    }

    fn edits_at_gate(&self, hold: &GateHold<'_>) -> Result<Option<GateEdits>, EngineError> {
        let Some(gate) = self.journal.with_state(|state| state.gates.open.clone()) else {
            // The end of the talk was cut: what is there now is what the human goes on from.
            self.wake_gate(hold)?;
            return Ok(None);
        };
        Ok(Some(GateEdits {
            step: gate.step,
            edits: marks::edits_since(&self.workspace.places(), &gate.repos)?,
            shared: self.workspace.mode() == WorkspaceMode::CurrentBranch,
            crowded: self.rollback_blocked(),
        }))
    }

    /// Writes down what the human changed since the open gate, before something else changes
    /// the code: an agent that works again, or a checkpoint that comes back.
    ///
    /// The gate is suspended from then on: whoever opens a talk holds the gate from before the
    /// talk to after this, or an answer could be taken in for code the agent already changes.
    pub fn suspend_gate(&self, hold: &GateHold<'_>) -> Result<(), EngineError> {
        let Some(gate) = self.edits_at_gate(hold)? else {
            return Ok(());
        };
        self.append(ExecutionEvent::HandEdits(HandEdits {
            step: gate.step,
            shared: gate.shared,
            repos: gate.edits.repos,
        }))
    }

    /// An agent finished working for the human: the gate that waits starts again from there. The
    /// caller settled the code of the points.
    pub fn reopen_gate(&self) -> Result<(), EngineError> {
        self.wake_gate(&self.hold_gate())
    }

    fn wake_gate(&self, hold: &GateHold<'_>) -> Result<(), EngineError> {
        match self
            .journal
            .with_state(|state| state.gates.suspended.clone())
        {
            Some(step) if self.talking().is_empty() => self.open_gate(hold, &step),
            _ => Ok(()),
        }
    }

    /// Before the answer to a gate is journaled. Refuses it when files changed that the human
    /// did not see (`words.seen`). Then writes down what they
    /// changed, their comments, and the code the next review compares with.
    ///
    /// `from_device`: a phone answers for the code it showed and no other. Its gate waits, and
    /// the revision is that of now, whoever else writes in the folder.
    pub fn close_gate(
        &self,
        hold: &GateHold<'_>,
        request: &RequestId,
        step: &StepId,
        review: bool,
        words: ReviewWords,
        from_device: bool,
    ) -> Result<(), EngineError> {
        let gate = self.edits_at_gate(hold)?;
        if from_device && gate.as_ref().is_none_or(|gate| gate.step != *step) {
            return Err(EngineError::CodeChanged);
        }
        // What the human did not say they saw is what waited for them: nothing changed since.
        let waited = gate.as_ref().map(|gate| gate.edits.revision.clone());
        if let Some(gate) = gate {
            let edited = !gate.edits.repos.is_empty();
            match words.seen.as_deref() {
                None if edited => return Err(EngineError::HandEdits),
                None if from_device => return Err(EngineError::CodeChanged),
                // Other runs that write in this folder would change it all the time: what they
                // do is written down, and does not hold the human back.
                Some(seen) if seen != gate.edits.revision && (from_device || !gate.crowded) => {
                    return Err(EngineError::CodeChanged);
                }
                _ => {}
            }
            if edited {
                self.append(ExecutionEvent::HandEdits(HandEdits {
                    step: gate.step,
                    shared: gate.shared,
                    repos: gate.edits.repos,
                }))?;
            }
        }
        let repos = self.mark_code()?;
        self.append(ExecutionEvent::GateAnswered(GateAnswered {
            request: request.clone(),
            step: step.clone(),
            review,
            repos,
            message: words.message,
            comments: words.comments,
            saw: ReviewSeen {
                code: words.seen.or(waited),
                documents: words.documents,
                points: words.points,
                open: words.open,
            },
        }))
    }

    /// What an agent is told about the files changed by hand in this run. Empty without any.
    pub fn hand_edits_prompt(&self) -> String {
        let records = self
            .journal
            .with_state(|state| state.gates.hand_edits.clone());
        if records.is_empty() {
            return String::new();
        }
        let mut kept = String::new();
        let mut aside = String::new();
        let mut shared = false;
        for record in &records {
            shared |= record.edits.shared;
            for repo in &record.edits.repos {
                match record.put_aside.get(&repo.repo) {
                    None => describe(&mut kept, repo),
                    Some(safety) => {
                        let _ = writeln!(aside, "Saved in `{safety}`:");
                        describe(&mut aside, repo);
                    }
                }
            }
        }
        let mut out = String::new();
        if !kept.is_empty() {
            out.push_str(
                "## Files changed by hand\n\nWhile this run waited for an answer, the human \
                 changed the code themselves. Keep these changes: do not undo, overwrite or \
                 reformat them. Read these files again before you edit them.\n\n",
            );
            if shared {
                out.push_str(
                    "The run works directly on the branch of the repository: some of these \
                     changes may come from another program. Keep them too.\n\n",
                );
            }
            out.push_str(&kept);
            out.push('\n');
        }
        if !aside.is_empty() {
            out.push_str(
                "## Files the human changed, put aside since\n\nThe code went back to an \
                 earlier checkpoint after these changes, so the files no longer hold them. Do \
                 not bring them back on your own; read them there if the feedback refers to \
                 them (`git diff HEAD <ref> -- <path>`).\n\n",
            );
            out.push_str(&aside);
            out.push('\n');
        }
        out
    }
}

fn describe(out: &mut String, repo: &RepoEdits) {
    let _ = writeln!(out, "Repository {}:", repo.repo);
    for file in repo.files.iter().take(MAX_TOLD) {
        let _ = match (file.change, &file.from) {
            (FileChange::Renamed, Some(from)) => {
                writeln!(out, "- `{}` (renamed from `{from}`)", file.path)
            }
            (change, _) => {
                let what = match change {
                    FileChange::Added => "new",
                    FileChange::Deleted => "deleted",
                    FileChange::Modified | FileChange::Renamed => "edited",
                };
                writeln!(out, "- `{}` ({what})", file.path)
            }
        };
    }
    let more = repo
        .file_count()
        .saturating_sub(u32::try_from(MAX_TOLD.min(repo.files.len())).unwrap_or(u32::MAX));
    if more > 0 {
        let _ = writeln!(out, "- and {more} more files");
    }
    for commit in &repo.commits {
        let _ = writeln!(out, "- commit {} \"{}\"", commit.id, commit.title);
    }
    if repo.more_commits > 0 {
        let _ = writeln!(out, "- and {} more commits", repo.more_commits);
    }
    if repo.rewritten {
        out.push_str("- the branch was rebased, reset or switched\n");
    }
    if repo.unknown {
        out.push_str("- something may have changed, HoneyPot cannot tell what\n");
    }
}
