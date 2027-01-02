//! What a line of a trace says.

use std::collections::{BTreeMap, BTreeSet};

use honeypot_core::{
    AgentRunStatus, DocumentKind, ExecutionStatus, HarnessKind, StepState, TokenUsage,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// One line: what happened, when it **began**, and what it took.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub at: Timestamp,
    /// Absent: it takes no time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Running id of the agent (`dev-1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(flatten)]
    pub what: What,
}

impl Line {
    /// Something that happens now.
    pub fn now(what: What) -> Self {
        Self {
            at: Timestamp::now(),
            ms: None,
            task: None,
            run: None,
            agent: None,
            what,
        }
    }

    /// It ends now, `took` after it began.
    #[must_use]
    pub fn took(mut self, took: std::time::Duration) -> Self {
        self.ms = Some(millis(took));
        self.at = self.at.checked_sub(took).unwrap_or(self.at);
        self
    }

    #[must_use]
    pub fn task(mut self, task: impl Into<String>) -> Self {
        self.task = Some(task.into());
        self
    }

    #[must_use]
    pub fn run(mut self, run: impl Into<String>) -> Self {
        self.run = Some(run.into());
        self
    }

    #[must_use]
    pub fn agent(mut self, agent: impl Into<String>) -> Self {
        self.agent = Some(agent.into());
        self
    }
}

pub(crate) fn millis(took: std::time::Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum What {
    /// The service started: what ran before it is over.
    Service {
        version: String,
        debug: bool,
    },
    Run {
        status: ExecutionStatus,
    },
    /// The folders of a run were made ready (worktrees, attachments), before its first step.
    Prepared {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        failed: bool,
    },
    Step {
        step: String,
        state: StepState,
    },
    /// An agent was created.
    Created {
        profile: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        worker: bool,
    },
    Status {
        status: AgentRunStatus,
    },
    /// Somebody waits for the human from now on.
    Asked {
        request: String,
        /// A permission, or the kind of the question.
        kind: String,
    },
    Answered {
        request: String,
        /// Nobody answered: it was taken back.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        withdrawn: bool,
        /// The concierge answered for the human.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        concierge: bool,
    },
    /// The process of an agent started, or could not. `ms`: what the start took.
    Session(SessionStart),
    /// A turn of an agent, from the message that starts it to its end.
    Turn(Box<AgentWork>),
    /// A call of a tool that took long ([`Limits::slow_tool`](crate::Limits)).
    Tool {
        tool: String,
        /// The program a shell ran, when its name is plain.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        program: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        failed: bool,
    },
    /// A session of the concierge: a wake-up or a small job. `ms`: once it has its slot.
    Concierge {
        wake: String,
        /// `digest`, `task`, or the name of the job (`note`…).
        work: String,
        harness: HarnessKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        queued_ms: u64,
        /// What it was given to read: its rules, then its message.
        rules_bytes: u64,
        prompt_bytes: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tokens: Option<TokenUsage>,
        outcome: String,
    },
    /// A batch of work was written in the logbook. `ms`: reading the journals and Git, told once
    /// for those found together.
    Batch {
        batch: String,
        number: u32,
        /// How long the work lasted.
        work_ms: u64,
        /// From the end of the work to this line in the logbook.
        late_ms: u64,
        agents: u32,
        documents: u32,
    },
    /// The note of a batch was asked for: this is the text the human reads first.
    Note {
        batch: String,
        /// The human asked for it. Otherwise it came by itself.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        asked: bool,
        /// From the end of the work to the end of the note.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        late_ms: Option<u64>,
        /// What it was written from.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_bytes: Option<u64>,
        /// Lines of the answer that were not kept.
        #[serde(default, skip_serializing_if = "is_zero")]
        refused_lines: u32,
        end: NoteEnd,
    },
    /// The human rewrote the note of a batch.
    Corrected {
        batch: String,
    },
    /// A version of a document was published.
    Document {
        name: String,
        kind: DocumentKind,
        version: u32,
        summary_bytes: u64,
        items: u32,
    },
    /// The order or the comments of the summary page were changed.
    Edition {
        revision: u64,
        blocks: u32,
    },
    /// What is called all the time, added up since `at`.
    Calls {
        family: Family,
        name: String,
        count: u64,
        total_ms: u64,
        max_ms: u64,
        #[serde(default, skip_serializing_if = "is_zero_u64")]
        bytes: u64,
    },
    /// One of them took long ([`Limits::slow_call`](crate::Limits)).
    Slow {
        family: Family,
        name: String,
    },
    /// Lines that were not written: too many at once.
    Lost {
        count: u64,
    },
    /// Written by a later version.
    #[serde(other)]
    Unknown,
}

/// Why a turn started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The beginning of its work.
    Start,
    /// The human wrote.
    Human,
    /// The concierge wrote, for the human.
    Concierge,
    /// The human answered a question it had asked.
    Answer,
    /// Results of its agents, or messages of other ones.
    Agents,
    /// It stopped before the end of its work.
    Reminder,
    /// The service restarted.
    Restart,
    /// Another account, or its harness signed in again.
    Account,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnEnd {
    Completed,
    /// By the human.
    Stopped,
    /// It waits for a human for so long that its process was stopped.
    Parked,
    SignedOut,
    OutOfCredit,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionStart {
    pub profile: String,
    pub harness: HarnessKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// It goes on with its conversation.
    pub resumed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// Its conversation is lost: it is told what was done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub handover: bool,
    /// How long it waited for its slot before.
    pub queued_ms: u64,
    /// The instructions of its profile.
    pub instructions_bytes: u64,
    /// The tools of HoneyPot, as they are described to it. A harness may show them later, or never.
    pub tools_bytes: u64,
    pub skills: u32,
    pub mcp_servers: u32,
}

/// What an agent did in one turn.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentWork {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessKind>,
    /// Absent: the one its harness chooses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// More than one: they came together.
    pub causes: BTreeSet<Cause>,
    /// The message that starts the turn.
    pub prompt_bytes: u64,
    /// The part of it HoneyPot wrote: its rules, its news. Neither the task nor the words of the
    /// human are in it.
    pub own_bytes: u64,
    /// The part of it told once more, as another account takes over.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub again_bytes: u64,
    /// What HoneyPot added while the turn ran, beside the answers of its tools.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub added_bytes: u64,
    /// To the first thing the harness says or does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_ms: Option<u64>,
    /// While at least one tool worked.
    pub tools_ms: u64,
    pub tools: BTreeMap<String, ToolUse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<TokenUsage>,
    /// What its context holds at the end, in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub compacted: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<TurnEnd>,
}

/// The calls of one tool in a turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolUse {
    pub n: u32,
    pub ms: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failed: u32,
    /// What the agent wrote to call it, then what it read back.
    pub sent: u64,
    pub read: u64,
}

impl ToolUse {
    pub fn add(&mut self, other: Self) {
        self.n += other.n;
        self.ms += other.ms;
        self.failed += other.failed;
        self.sent += other.sent;
        self.read += other.read;
    }
}

/// What became of a note.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteEnd {
    Saved,
    /// Why there is none, in one word (`budget`, `quota`, `unusable_answer`…).
    None(String),
}

/// What [`Tracer::call`](crate::Tracer::call) adds up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// A route of the local API.
    Api,
    /// A command of Git.
    Git,
    /// A line in a journal, flushed to the disk.
    Journal,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "the shape serde asks for"
)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "the shape serde asks for"
)]
fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}
