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
mod agent_review;
mod board;
mod deliveries;
mod entrusted;
mod execution;
mod gates;
mod global;
mod kept_plan;
mod lanes;
mod latest_report;
mod logbook;
mod mail;
mod point_marks;
mod point_rounds;
mod point_state;
mod point_words;
mod project;
mod pulse;
pub mod requests;
mod result_facts;
mod said;
mod session;
mod shared_files;
mod suggestion;
mod task;
mod task_glance;
mod task_point;
mod task_sending;
mod task_versions;
mod team_lanes;
mod team_seen;
mod thread;
mod tokens;
mod tracking;
mod transcript;
mod work_seen;

use serde::{Serialize, de::DeserializeOwned};

use crate::event::{EventEnvelope, EventPayload};

pub use account::{AccountInUse, AccountsInUse, session_account};
pub use board::TaskBoard;
pub use deliveries::Delivered;
pub use execution::{
    AgentTrack, ArtifactRecord, CheckpointRecord, ErrorGroup, ExecutionState, PendingKind,
    PendingRequest, RestoreRecord, RewindRecord, StepRecord, StepRun, WorkspaceRecord,
    WorktreeRecord,
};
pub use gates::{Gates, HandEditsRecord, LastReview};
pub use global::{DeviceRecord, GlobalState, ProjectRecord, QuotaBlock};
pub use lanes::{AgentLane, lanes};
pub use latest_report::{changes_since, latest_report};
pub use logbook::{BatchEntry, MAX_BATCHES, NoteRecord, Recap, Standing};
pub use mail::{Coordination, MailRecord, RequestCount};
pub use point_marks::{LastMark, MarkedAt, PointMarks, PointSpan};
pub use point_rounds::{BeforeSending, PointAnswer, PointOpinion, PointRound, PointUndo, SentTo};
pub use point_state::{PointState, PointView, point_state};
pub use point_words::{before_points, holds_point, points_for_agent, points_given};
pub use project::{ChatRecord, ProjectState};
pub use pulse::{
    Activity, AgentPulse, AgentWait, CheckResult, FileOutcome, OpenAction, PlanSource, PlanTrack,
    TouchedFile, WaitReason,
};
pub use result_facts::{
    QuestionCount, ResultDocument, ResultFacts, ResultFailure, ResultTarget, RunResult, WorkKind,
    code_written, result_for,
};
pub use said::plain;
pub use session::{agent_context, agent_settings, unanswered};
pub use shared_files::SharedFile;
pub use suggestion::reply_suggestion;
pub use task::{
    ExecutionRef, ProposalRecord, ScheduledLaunch, TaskRecord, TaskState, TeamAnswer,
    UnsortedMessage,
};
pub use task_glance::{
    FactKind, FileCount, GlanceAction, GlanceAgent, GlanceFact, LeadAgent, MAX_FACTS,
    MAX_GLANCE_AGENTS, MAX_NEXT_POINTS, NextPoint, OpenQuestions, PlanCount, PlanKind, PointCount,
    RunGlance, SAID_CHARS, Said, TaskGlance, TestResult, TestSource, count_points,
};
pub use task_point::{TASK_POINTS, TaskPoint, WithdrawnPoint};
pub use task_sending::OpenSending;
pub use team_lanes::{LaneSpan, LaneState, MAX_SPANS, TeamLane, team_lanes};
pub use team_seen::{AgentDown, HandBackRecord, SharedCopy, TeamSeen, VersionsRecord};
pub use thread::{
    ProposalResolution, QuestionAnswer, ThreadEntry, ThreadItem, run_thread, task_thread,
};
pub use tokens::{TokenTotal, Tokens};
pub use tracking::{Tracking, tells_progress};
pub use transcript::{
    SessionSummary, TranscriptEntry, TranscriptIndex, TranscriptItem, sessions, transcript,
};
pub use work_seen::WorkSeen;
pub(crate) use work_seen::{AgentWork, FailingCheck, MAX_ATTEMPTS, RewrittenFile, Written};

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
pub(crate) mod test_util;
