//! Projections: in-memory state folded from a journal (spec §3, event sourcing).
//!
//! A projection is a pure, deterministic fold: the same events in the same order
//! always give the same state. It only reads the envelope (no clock, no I/O), so a
//! state rebuilt by replaying a journal equals the state maintained event by event.
//!
//! States are `Serialize + Deserialize` so that the store can snapshot them.
//! Events referring to unknown entities (a task that does not exist…) are ignored:
//! a projection never fails, the journal is the source of truth.

mod account;
mod board;
mod execution;
mod gates;
mod global;
mod lanes;
mod mail;
mod project;
mod pulse;
mod session;
mod shared_files;
mod task;
mod task_glance;
mod task_point;
mod task_sending;
mod task_versions;
mod thread;
mod tokens;
mod tracking;
mod transcript;

use serde::{Serialize, de::DeserializeOwned};

use crate::event::{EventEnvelope, EventPayload};

pub use account::{AccountInUse, AccountsInUse, session_account};
pub use board::TaskBoard;
pub use execution::{
    AgentTrack, ArtifactRecord, CheckpointRecord, ErrorGroup, ExecutionState, PendingKind,
    PendingRequest, RestoreRecord, RewindRecord, StepRecord, StepRun, WorkspaceRecord,
    WorktreeRecord,
};
pub use gates::{Gates, HandEditsRecord, LastReview};
pub use global::{DeviceRecord, GlobalState, ProjectRecord, QuotaBlock};
pub use lanes::{AgentLane, lanes};
pub use mail::{Coordination, MailRecord, RequestCount};
pub use project::{ChatRecord, ProjectState};
pub use pulse::{
    Activity, AgentPulse, AgentWait, CheckResult, FileOutcome, OpenAction, PlanSource, PlanTrack,
    TouchedFile, WaitReason,
};
pub use session::{agent_context, agent_settings, unanswered};
pub use shared_files::SharedFile;
pub use task::{
    ExecutionRef, ProposalRecord, ScheduledLaunch, TaskRecord, TaskState, UnsortedMessage,
};
pub use task_glance::{
    FactKind, FileCount, GlanceAction, GlanceAgent, GlanceFact, LeadAgent, MAX_FACTS,
    MAX_GLANCE_AGENTS, MAX_NEXT_POINTS, NextPoint, PlanCount, PlanKind, PointCount, SAID_CHARS,
    Said, TaskGlance, TestResult, TestSource,
};
pub use task_point::{TASK_POINTS, TaskPoint};
pub use task_sending::OpenSending;
pub use thread::{
    ProposalResolution, QuestionAnswer, ThreadEntry, ThreadItem, run_thread, task_thread,
};
pub use tokens::{TokenTotal, Tokens};
pub use tracking::{Tracking, tells_progress};
pub use transcript::{SessionSummary, TranscriptEntry, TranscriptItem, sessions, transcript};

/// State computed from a journal of `Self::Event`.
pub trait Projection: Default + Serialize + DeserializeOwned {
    type Event: EventPayload;

    /// Version of the serialized **state** shape. Bump it when the state type
    /// changes: older snapshots are then discarded and the journal is replayed.
    const STATE_VERSION: u32;

    /// Folds one event into the state.
    fn apply(&mut self, envelope: &EventEnvelope<Self::Event>);

    /// Builds the state from scratch by replaying `events` in order.
    fn replay<'a, I>(events: I) -> Self
    where
        I: IntoIterator<Item = &'a EventEnvelope<Self::Event>>,
        Self::Event: 'a,
    {
        let mut state = Self::default();
        for envelope in events {
            state.apply(envelope);
        }
        state
    }
}

#[cfg(test)]
pub(crate) mod test_util {
    use jiff::Timestamp;

    use crate::event::{EventEnvelope, EventPayload};

    /// Wraps events in envelopes with seq 1, 2, 3… and deterministic timestamps.
    pub fn envelopes<E: EventPayload>(events: Vec<E>) -> Vec<EventEnvelope<E>> {
        events
            .into_iter()
            .zip(1u64..)
            .map(|(event, seq)| EventEnvelope {
                v: E::SCHEMA_VERSION,
                seq,
                ts: Timestamp::from_second(1_800_000_000 + seq as i64).unwrap(),
                event,
            })
            .collect()
    }
}
