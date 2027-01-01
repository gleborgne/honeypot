//! HoneyPot domain types.
//!
//! This crate depends on neither the UI, nor storage, nor any specific harness.
//! All other crates build on it (spec §3: "UI-independent core").

/// Version of the API between a service and its clients. The app and a service of another machine
/// are updated apart: raise it with each change an older side would misread. A new optional field
/// or a new route is not one.
pub const API_VERSION: u32 = 1;

pub mod accounts;
pub mod agent_review;
pub mod answered;
pub mod batch;
pub mod capabilities;
pub mod checks;
pub mod code;
pub mod command_line;
pub mod commands;
pub mod concierge;
pub mod document;
pub mod edition;
pub mod event;
pub mod family;
pub mod file_class;
pub mod groups;
pub mod harness;
pub mod ids;
pub mod launch;
pub mod limits;
pub mod mobile;
pub mod models;
pub mod orphans;
pub mod pictures;
pub mod plan;
pub mod point_place;
pub mod private_draft;
pub mod private_note;
pub mod project_conversation;
pub mod project_memory;
pub mod project_overview;
pub mod projection;
pub mod pull_request;
pub mod remark;
pub mod repeat;
pub mod review_guide;
pub mod roles;
pub mod runs_on;
pub mod sections;
pub mod sent;
pub mod session;
pub mod stall;
pub mod status;
pub mod team_plan;
pub mod team_view;
pub mod ticket;
pub mod tokens;
pub mod visit;

pub use accounts::AccountRef;
pub use agent_review::{AgentReview, AgentReviewState, ReviewFailure, ReviewScope};
pub use batch::{BatchFacts, BatchId, BatchNote, BatchOutcome};
pub use capabilities::{
    AgentOption, FOLDER_GRANT, HONEYPOT_MCP_SERVER, McpServer, McpTransport, ToolSelection,
};
pub use code::CodeStart;
pub use commands::SlashCommand;
pub use concierge::{
    ConciergeEvent, DigestTime, ScheduleState, SkipReason, WakeFailure, WakeTrigger,
};
pub use document::{
    Actor, AgentRef, AnswerRecord, DocumentKind, DocumentRecord, ItemCounts, ItemEntry, ItemRecord,
    ItemSpec, ItemStatus, Progress, QuestionRecord, SentAnswer, TryAnswer, TryRecord,
    VersionRecord, asks_question, is_summary, same_question,
};
pub use event::team::{
    FileVersion, HandBack, SameFile, TeamChoice, TeamEvent, VersionChoice, Versions,
};
pub use event::{
    AccountSwitched, AgentMailSent, AgentOutOfCredit, AgentReviewChange, AgentReviewEvent,
    AnswerDelivery, AnswerSource, Attachment, BackgroundCommand, BackgroundCommandChanged,
    BackgroundKind, BackgroundStatus, BatchClosed, BatchNoted, Delivery, DocumentAnswerDelivery,
    DocumentDiscussed, DocumentQuestion, DocumentQuestionAnswered, DocumentTry,
    DocumentTryAnswered, EditedFile, EventEnvelope, EventPayload, ExecutionEvent, FileChange,
    GateAnswered, GateOpened, GlobalEvent, HandCommit, HandEdits, HumanAnswer, HumanRequestKind,
    LearnScope, MailOutcome, MessageDelivery, NoteLines, NoteSide, OpenChoice, OpenPoints,
    PermissionDecision, PlaceLines, PointChange, PointChanged, PointEdge, PointMark, PointPlace,
    PointPromise, PointsOrdered, PointsPromised, PointsReceived, PointsSending, PointsTo,
    ProjectEvent, QuestionOption, ReplySuggested, RepoEdits, RepoMark, ReviewNote, ReviewSeen,
    RunOrigin, SourceKind, SwitchCause, TaskEvent, TaskFollows, TaskUpdate, TaskUpdateKind,
    TryPlace, TryVerdict, WorkDelivered, WorkMode, WorkspaceRepo, WorktreeRepo,
};
pub use family::StateFamily;
pub use file_class::{FileClass, file_class};
pub use groups::{ProjectGroup, ProjectTree, RemovedGroup, TaskLinks};
pub use harness::HarnessKind;
pub use ids::{
    ChatId, DeviceId, ExecutionId, GroupId, MachineId, ProjectId, RequestId, StepId, TaskId,
};
pub use launch::LaunchEnd;
pub use limits::{AccountLimits, LimitReading, LimitReport, LimitWindow};
pub use plan::{PlanStatus, PlanStep};
pub use point_place::{Relocated, relocate};
pub use private_draft::{PrivatePoint, ReviewDraft};
pub use private_note::PrivateNote;
pub use projection::{ExecutionState, GlobalState, ProjectState, Projection, TaskBoard, TaskState};
pub use remark::{Remark, RemarkPlace};
pub use roles::{RoleFallback, RoleModel, RoleModels, TeamRole};
pub use runs_on::RunsOn;
pub use session::{AccessMode, ContextUse, SessionControls, SessionSettings, SettingsChange};
pub use stall::{
    CirclesCause, StallAlert, StallAttempt, StallDetails, StallRule, StallThresholds, stall_alerts,
};
pub use status::{AgentRole, AgentRunStatus, ExecutionStatus, KanbanColumn, StepState};
pub use ticket::{Ticket, TicketAccount, TicketAccountDraft, TicketLine, TicketSite};
pub use tokens::TokenUsage;
pub use visit::Visit;
